//! The resolver: what the typed profile of a row says in an engine's own arguments, and what the
//! rules of the engine say about the readings of a launch.
//!
//! The profile is engine-neutral and the arguments are not, so the two meet in a table of
//! [`Cell`]s: one place of the profile per declared field. Rendering asks the cells what the
//! profile states and writes it with the first spelling of the field's flags and the engine's word
//! (`KnobDecl::words`), in the order the spec declares the fields; a typed knob the engine has no
//! field for is refused by name. `lift` goes the other way through the same cells.
//!
//! The rules (`EngineSpec::rules`) are judged over readings ([`judge`]): a finding when raw
//! arguments break one (a warning, M-6), a refusal when only a typed knob does. `check_profile`
//! asks the same of a row when the catalog loads.
//!
//! A leaf of the catalog and of the backend adapters: it names `backend_kind` and the profile.

use super::argv::option_occurrences;
use super::error::LaunchError;
use super::follow::follow_memory;
use super::knobs::{
    Finding, KnobSource, PrecedenceNote, Reading, RowKeys, Sources, as_read, carrier_stated, merge,
    read_source,
};
use super::reasoning_cells;
use crate::backend_kind::capabilities::SlotContext;
use crate::backend_kind::engine::EngineSpec;
use crate::backend_kind::knobs::{Bound, Cond, Knob, KnobDecl, Rule, Subject, Test, ValueRule};
use crate::config::schema_v2::{
    ExpertsInRam, GpuLayers, KvPair, KvPool, KvPrecision, PlacementMode, ReasoningBudget,
    ReasoningMode, RopeScaling, SlotPolicy, SpeculativeMode, TokenLimit, VisionProjector,
};
use crate::config::{ModelConfig, Profile};

/// The typed knobs of a row, rendered: the arguments, in the spec's order, and the notes for the
/// fields the row's raw arguments state as well.
#[derive(Default)]
pub(crate) struct TypedRow {
    pub(crate) args: Vec<String>,
    pub(crate) notes: Vec<PrecedenceNote>,
}

/// A word of the profile, as the catalog spells it, and back.
pub(super) trait Spell: Sized {
    fn spell(&self) -> String;
    /// The value `word` spells, or `None` when the profile cannot hold it. Spelling the value
    /// again gives `word`.
    fn parse(word: &str) -> Option<Self>;
}

/// A whole number the way the profile writes it: no sign, no leading zero, no padding.
fn whole(word: &str) -> Option<u32> {
    word.parse::<u32>()
        .ok()
        .filter(|number| number.to_string() == word)
}

impl Spell for u32 {
    fn spell(&self) -> String {
        self.to_string()
    }

    fn parse(word: &str) -> Option<Self> {
        whole(word)
    }
}

/// A switch: the profile's `true` and `false` are the `on` and `off` a flag reads as.
impl Spell for bool {
    fn spell(&self) -> String {
        let word = if *self { "on" } else { "off" };
        word.to_owned()
    }

    fn parse(word: &str) -> Option<Self> {
        match word {
            "on" => Some(true),
            "off" => Some(false),
            _ => None,
        }
    }
}

/// A decimal number, kept as written (`0.80` is not `0.8`).
struct Decimal(String);

impl Spell for Decimal {
    fn spell(&self) -> String {
        self.0.clone()
    }

    fn parse(word: &str) -> Option<Self> {
        word.parse::<f64>()
            .is_ok_and(f64::is_finite)
            .then(|| Self(word.to_owned()))
    }
}

/// Text the engine reads and the profile does not (a path, a tensor rule), kept as written.
struct Text(String);

impl Spell for Text {
    fn spell(&self) -> String {
        self.0.clone()
    }

    fn parse(word: &str) -> Option<Self> {
        (!word.is_empty()).then(|| Self(word.to_owned()))
    }
}

/// A count, a few words of its own, and anything else the engine takes as written.
macro_rules! counted {
    ($ty:ident, $count:ident, { $($variant:ident = $word:literal),* }, $other:ident) => {
        impl Spell for $ty {
            fn spell(&self) -> String {
                match self {
                    Self::$count(count) => count.to_string(),
                    $(Self::$variant => $word.to_owned(),)*
                    Self::$other(text) => text.clone(),
                }
            }

            fn parse(word: &str) -> Option<Self> {
                if word.is_empty() {
                    return None;
                }
                Some(match word {
                    $($word => Self::$variant,)*
                    _ => whole(word).map_or_else(|| Self::$other(word.to_owned()), Self::$count),
                })
            }
        }
    };
}

counted!(GpuLayers, Count, { Auto = "auto", All = "all" }, Other);
counted!(ReasoningBudget, Tokens, { Unlimited = "unlimited" }, Other);
counted!(TokenLimit, Tokens, { Unlimited = "unlimited" }, Other);

/// A few words, and anything else the engine takes as written.
macro_rules! worded {
    ($ty:ident, { $($variant:ident = $word:literal),* }, $other:ident) => {
        impl Spell for $ty {
            fn spell(&self) -> String {
                match self {
                    $(Self::$variant => $word.to_owned(),)*
                    Self::$other(text) => text.clone(),
                }
            }

            fn parse(word: &str) -> Option<Self> {
                match word {
                    "" => None,
                    $($word => Some(Self::$variant),)*
                    _ => Some(Self::$other(word.to_owned())),
                }
            }
        }
    };
}

worded!(
    SpeculativeMode,
    { Off = "off", Mtp = "mtp", Draft = "draft", Ngram = "ngram" },
    Other
);
worded!(
    ReasoningMode,
    { Auto = "auto", On = "on", Off = "off" },
    Other
);

/// A closed set of words.
macro_rules! closed {
    ($ty:ident, { $($variant:ident = $word:literal),* }) => {
        impl Spell for $ty {
            fn spell(&self) -> String {
                match self {
                    $(Self::$variant => $word.to_owned(),)*
                }
            }

            fn parse(word: &str) -> Option<Self> {
                match word {
                    $($word => Some(Self::$variant),)*
                    _ => None,
                }
            }
        }
    };
}

closed!(RopeScaling, { Off = "off", Linear = "linear", Yarn = "yarn" });
closed!(PlacementMode, { Fit = "fit", Manual = "manual" });
closed!(VisionProjector, { Auto = "auto", Off = "off" });

impl Spell for SlotPolicy {
    fn spell(&self) -> String {
        self.as_str().to_owned()
    }

    fn parse(word: &str) -> Option<Self> {
        Self::from_word(word)
    }
}

impl Spell for KvPool {
    fn spell(&self) -> String {
        match self {
            Self::Tokens(tokens) => tokens.to_string(),
            Self::Auto => "auto".to_owned(),
        }
    }

    fn parse(word: &str) -> Option<Self> {
        if word == "auto" {
            Some(Self::Auto)
        } else {
            whole(word).map(Self::Tokens)
        }
    }
}

/// One place of the typed profile, tied to the declared field it reads and writes. The functions
/// speak the profile's words; the engine's own are the declaration's (`KnobDecl::words`).
pub(super) struct Cell {
    pub(super) knob: Knob,
    pub(super) field: &'static str,
    /// The field of the profile as the catalog writes it, for a refusal to name.
    pub(super) name: &'static str,
    /// What the profile states for the field, in the order it is written. Empty when it states
    /// nothing, or when the adapter owns the option.
    pub(super) show: fn(&EngineSpec, &Profile) -> Vec<String>,
    /// Sets the field from a word of the profile. `false` when the word has no typed form.
    pub(super) take: fn(&mut Profile, &str) -> bool,
    /// Unsets the field.
    pub(super) clear: fn(&mut Profile),
    /// What the profile states for the field, when that is not what is written (the option is
    /// the adapter's, or a figure that equals the engine's own is left out): the lift checks a
    /// value against this, so that it can tell what a field holds from what the render shows.
    pub(super) read: Option<fn(&Profile) -> Vec<String>>,
}

impl Cell {
    /// What the profile states for the field, whether or not the render writes it.
    pub(super) fn state(&self, spec: &EngineSpec, profile: &Profile) -> Vec<String> {
        self.read
            .map_or_else(|| (self.show)(spec, profile), |read| read(profile))
    }
}

macro_rules! cell {
    ($knob:ident, $field:literal, $name:literal, $get:expr, $set:expr) => {
        Cell {
            knob: Knob::$knob,
            field: $field,
            name: $name,
            show: |_, profile| ($get)(profile).iter().map(Spell::spell).collect(),
            take: |profile, word| match Spell::parse(word) {
                Some(value) => {
                    ($set)(profile, Some(value));
                    true
                }
                None => false,
            },
            clear: |profile| ($set)(profile, None),
            read: None,
        }
    };
}

/// A field of a part of the profile (`sampling.temperature`).
macro_rules! nested {
    ($knob:ident, $field:literal, $name:literal, $outer:ident . $inner:ident : $ty:ty) => {
        cell!(
            $knob,
            $field,
            $name,
            |profile: &Profile| -> Option<$ty> {
                profile.$outer.as_ref().and_then(|part| part.$inner.clone())
            },
            |profile: &mut Profile, value: Option<$ty>| {
                profile.$outer.get_or_insert_with(Default::default).$inner = value;
            }
        )
    };
    ($knob:ident, $field:literal, $name:literal, $outer:ident . $inner:ident : String as $wrap:ident) => {
        cell!(
            $knob,
            $field,
            $name,
            |profile: &Profile| -> Option<$wrap> {
                profile
                    .$outer
                    .as_ref()
                    .and_then(|part| part.$inner.clone())
                    .map($wrap)
            },
            |profile: &mut Profile, value: Option<$wrap>| {
                profile.$outer.get_or_insert_with(Default::default).$inner =
                    value.map(|wrapped| wrapped.0);
            }
        )
    };
}

/// A field of the profile itself.
macro_rules! top {
    ($knob:ident, $field:literal, $name:literal, $item:ident : $ty:ty) => {
        cell!(
            $knob,
            $field,
            $name,
            |profile: &Profile| -> Option<$ty> { profile.$item.clone() },
            |profile: &mut Profile, value: Option<$ty>| {
                profile.$item = value;
            }
        )
    };
}

/// Whether an engine has to be told its slot count to split its context: it runs another number
/// when nothing says, and sets a unified cache itself.
fn count_is_written(spec: &EngineSpec) -> bool {
    spec.caps
        .parallel_slots
        .and_then(|slots| slots.default_when_absent)
        .is_some_and(|absent| absent.count != 1 || absent.forces_unified_kv)
}

/// The slot count the profile states, and nothing else: a row without one runs the engine's own
/// count (llama.cpp: four slots in one pool), as a v1 row without `-np` does. A policy that
/// splits the context cannot do it without a count, and the profile counts an unset one as one
/// slot where it works the context out.
fn slot_count(spec: &EngineSpec, profile: &Profile) -> Vec<String> {
    let splits = profile.slot_policy == Some(SlotPolicy::SplitEvenly) && count_is_written(spec);
    let count = profile.slots.or_else(|| splits.then_some(1));
    count
        .filter(|count| *count != 1 || !one_is_unstated(spec))
        .iter()
        .map(u32::to_string)
        .collect()
}

/// Whether the engine counts one request at a time as zero (`single_slot_value`, Strata and
/// PolyStrata): a count of one is then what no count says, and the option is left out. PolyStrata's
/// engine would run `--batch 1` as a batch of one with a sequence of its own.
fn one_is_unstated(spec: &EngineSpec) -> bool {
    spec.caps
        .parallel_slots
        .is_some_and(|slots| slots.single_slot_value == 0)
}

fn slot_unified(spec: &EngineSpec, profile: &Profile) -> Vec<String> {
    // A split cache is what an explicit count gives: it needs no switch, and no switch undoes
    // the unified cache of a count that is not stated. An engine whose context is not divided
    // has the one policy it has, and no switch for it.
    let switch = matches!(spec.caps.slot_context, SlotContext::SplitEvenly { .. });
    let pooled = switch && profile.slot_policy == Some(SlotPolicy::SharedPool);
    pooled
        .then(|| SlotPolicy::SharedPool.spell())
        .into_iter()
        .collect()
}

/// The KV type of one side of the cache: the one type of a profile that states both, else the
/// side of the pair.
fn kv_side(profile: &Profile, side: fn(&KvPair) -> &Option<String>) -> Vec<String> {
    match profile.kv.as_ref() {
        Some(KvPrecision::Both(kind)) => vec![kind.clone()],
        Some(KvPrecision::Pair(pair)) => side(pair).iter().cloned().collect(),
        None => Vec::new(),
    }
}

/// The one type of an engine that takes a single KV type for K and V (`--kv-dtype`): the type of a
/// profile that states both sides alike. A pair of two types, or one side, has no spelling there.
fn kv_single(profile: &Profile) -> Option<String> {
    match profile.kv.as_ref()? {
        KvPrecision::Both(kind) => Some(kind.clone()),
        KvPrecision::Pair(KvPair {
            k: Some(k),
            v: Some(v),
        }) if k == v => Some(k.clone()),
        KvPrecision::Pair(_) => None,
    }
}

/// Whether the engine declares one KV type for both sides, and the profile states it.
fn takes_single_kv(spec: &EngineSpec, profile: &Profile) -> bool {
    let single = spec
        .knobs
        .iter()
        .any(|decl| (decl.knob, decl.field) == (Knob::Kv, "dtype"));
    single && kv_single(profile).is_some()
}

/// The words of one side of the KV type for the render: none for an engine that takes one type
/// for both and is given one it can write (the `dtype` cell writes it), else the side.
fn kv_words(
    spec: &EngineSpec,
    profile: &Profile,
    side: fn(&KvPair) -> &Option<String>,
) -> Vec<String> {
    if takes_single_kv(spec, profile) {
        Vec::new()
    } else {
        kv_side(profile, side)
    }
}

/// Sets one side of the KV type; a type for both is split into its two sides first.
fn set_kv_side(
    profile: &mut Profile,
    side: fn(&mut KvPair) -> &mut Option<String>,
    kind: Option<String>,
) {
    let mut pair = match profile.kv.take() {
        Some(KvPrecision::Both(kind)) => KvPair {
            k: Some(kind.clone()),
            v: Some(kind),
        },
        Some(KvPrecision::Pair(pair)) => pair,
        None => KvPair::default(),
    };
    *side(&mut pair) = kind;
    profile.kv = (pair != KvPair::default()).then_some(KvPrecision::Pair(pair));
}

fn moe_layers(profile: &Profile) -> Option<u32> {
    match profile.placement.as_ref()?.moe_experts_in_ram {
        Some(ExpertsInRam::Layers(layers)) => Some(layers),
        _ => None,
    }
}

fn set_moe(profile: &mut Profile, value: Option<ExpertsInRam>) {
    profile
        .placement
        .get_or_insert_with(Default::default)
        .moe_experts_in_ram = value;
}

fn moe_all(profile: &Profile) -> bool {
    profile
        .placement
        .as_ref()
        .is_some_and(|placement| placement.moe_experts_in_ram == Some(ExpertsInRam::All))
}

/// Every place of the typed profile that some engine of the catalog writes. A cell is used on an
/// engine that declares its field; a profile that states a cell no declared field of the engine
/// matches is refused.
pub(super) const CELLS: &[Cell] = &[
    Cell {
        knob: Knob::Slots,
        field: "context",
        name: "context_per_slot",
        // The context is the adapter's own option (`-c`), worked out from the profile.
        show: |_, _| Vec::new(),
        take: |profile, word| {
            whole(word).is_some_and(|tokens| {
                profile.context_per_slot = Some(tokens);
                true
            })
        },
        clear: |profile| profile.context_per_slot = None,
        read: Some(|profile| {
            profile
                .context_per_slot
                .iter()
                .map(u32::to_string)
                .collect()
        }),
    },
    // The same figure on an engine that names its per-request ceiling: the adapter writes it from
    // the row's context.
    Cell {
        knob: Knob::Slots,
        field: "ceiling",
        name: "context_per_slot",
        show: |_, _| Vec::new(),
        take: |profile, word| {
            whole(word).is_some_and(|tokens| {
                profile.context_per_slot = Some(tokens);
                true
            })
        },
        clear: |profile| profile.context_per_slot = None,
        read: Some(|profile| {
            profile
                .context_per_slot
                .iter()
                .map(u32::to_string)
                .collect()
        }),
    },
    Cell {
        knob: Knob::Slots,
        field: "count",
        name: "slots",
        show: slot_count,
        take: |profile, word| {
            whole(word).filter(|count| *count > 0).is_some_and(|count| {
                profile.slots = Some(count);
                true
            })
        },
        clear: |profile| profile.slots = None,
        read: None,
    },
    Cell {
        knob: Knob::Slots,
        field: "unified",
        name: "slot_policy",
        show: slot_unified,
        take: |profile, word| {
            SlotPolicy::from_word(word).is_some_and(|policy| {
                profile.slot_policy = Some(policy);
                true
            })
        },
        clear: |profile| profile.slot_policy = None,
        read: Some(|profile| profile.slot_policy.iter().map(Spell::spell).collect()),
    },
    Cell {
        knob: Knob::Slots,
        field: "kv_pool",
        name: "kv_pool",
        // A pool as large as the per-request ceiling is what every engine has without the
        // option, so it states nothing.
        show: |_, profile| {
            let ceiling = profile.context_per_slot.map(KvPool::Tokens);
            let beyond = profile
                .kv_pool
                .iter()
                .filter(|pool| Some(*pool) != ceiling.as_ref());
            beyond.map(Spell::spell).collect()
        },
        take: |profile, word| {
            KvPool::parse(word).is_some_and(|pool| {
                profile.kv_pool = Some(pool);
                true
            })
        },
        clear: |profile| profile.kv_pool = None,
        read: Some(|profile| profile.kv_pool.iter().map(Spell::spell).collect()),
    },
    nested!(Placement, "gpu_layers", "placement.gpu_layers", placement.gpu_layers: GpuLayers),
    nested!(Placement, "fit", "placement.mode", placement.mode: PlacementMode),
    Cell {
        knob: Knob::Placement,
        field: "tensor_overrides",
        name: "placement.offload_rules",
        show: |_, profile| {
            profile
                .placement
                .as_ref()
                .map_or_else(Vec::new, |placement| placement.offload_rules.clone())
        },
        take: |profile, word| {
            Text::parse(word).is_some_and(|rule| {
                let placement = profile.placement.get_or_insert_with(Default::default);
                placement.offload_rules.push(rule.0);
                true
            })
        },
        clear: |profile| {
            if let Some(placement) = profile.placement.as_mut() {
                placement.offload_rules.clear();
            }
        },
        read: None,
    },
    Cell {
        knob: Knob::Placement,
        field: "cpu_moe_layers",
        name: "placement.moe_experts_in_ram",
        show: |_, profile| moe_layers(profile).iter().map(u32::to_string).collect(),
        take: |profile, word| {
            whole(word).is_some_and(|layers| {
                set_moe(profile, Some(ExpertsInRam::Layers(layers)));
                true
            })
        },
        clear: |profile| {
            if moe_layers(profile).is_some() {
                set_moe(profile, None);
            }
        },
        read: None,
    },
    Cell {
        knob: Knob::Placement,
        field: "cpu_moe",
        name: "placement.moe_experts_in_ram",
        show: |_, profile| {
            moe_all(profile)
                .then(|| "on".to_owned())
                .into_iter()
                .collect()
        },
        take: |profile, word| {
            let all = word == "on";
            if all {
                set_moe(profile, Some(ExpertsInRam::All));
            }
            all
        },
        clear: |profile| {
            if moe_all(profile) {
                set_moe(profile, None);
            }
        },
        read: None,
    },
    Cell {
        knob: Knob::Kv,
        field: "k",
        name: "kv.k",
        show: |spec, profile| kv_words(spec, profile, |pair| &pair.k),
        take: |profile, word| {
            Text::parse(word).is_some_and(|kind| {
                set_kv_side(profile, |pair| &mut pair.k, Some(kind.0));
                true
            })
        },
        clear: |profile| set_kv_side(profile, |pair| &mut pair.k, None),
        read: Some(|profile| kv_side(profile, |pair| &pair.k)),
    },
    Cell {
        knob: Knob::Kv,
        field: "v",
        name: "kv.v",
        show: |spec, profile| kv_words(spec, profile, |pair| &pair.v),
        take: |profile, word| {
            Text::parse(word).is_some_and(|kind| {
                set_kv_side(profile, |pair| &mut pair.v, Some(kind.0));
                true
            })
        },
        clear: |profile| set_kv_side(profile, |pair| &mut pair.v, None),
        read: Some(|profile| kv_side(profile, |pair| &pair.v)),
    },
    // One type for both sides, on an engine that takes one (`--kv-dtype`).
    Cell {
        knob: Knob::Kv,
        field: "dtype",
        name: "kv",
        show: |spec, profile| {
            let single = takes_single_kv(spec, profile);
            kv_single(profile).filter(|_| single).into_iter().collect()
        },
        take: |profile, word| {
            Text::parse(word).is_some_and(|kind| {
                profile.kv = Some(KvPrecision::Both(kind.0));
                true
            })
        },
        clear: |profile| profile.kv = None,
        read: None,
    },
    top!(Kv, "resident_tokens", "kv_resident", kv_resident: u32),
    nested!(Speculative, "method", "speculative.mode", speculative.mode: SpeculativeMode),
    nested!(Speculative, "draft_tokens", "speculative.depth", speculative.depth: u32),
    nested!(Speculative, "draft_tokens_min", "speculative.depth_min", speculative.depth_min: u32),
    nested!(Speculative, "draft_p_min", "speculative.p_min", speculative.p_min: String as Decimal),
    nested!(Speculative, "draft_model", "speculative.model", speculative.model: String as Text),
    nested!(Speculative, "ngram_n_match", "speculative.ngram_match", speculative.ngram_match: u32),
    nested!(Speculative, "ngram_n_min", "speculative.ngram_min", speculative.ngram_min: u32),
    nested!(Speculative, "ngram_n_max", "speculative.ngram_max", speculative.ngram_max: u32),
    // The thinking level. llama.cpp takes a mode (`--reasoning`), Strata and PolyStrata an effort
    // (`--reasoning-effort`); the two cells speak for one place of the profile, each for the
    // engine that declares its field (`reasoning_cells`).
    Cell {
        knob: Knob::Reasoning,
        field: "mode",
        name: "reasoning.mode",
        show: reasoning_cells::mode_unless_effort,
        take: reasoning_cells::take_mode,
        clear: reasoning_cells::clear_mode,
        read: None,
    },
    Cell {
        knob: Knob::Reasoning,
        field: "effort",
        name: "reasoning.mode",
        show: reasoning_cells::effort_words,
        take: reasoning_cells::take_mode,
        clear: reasoning_cells::clear_mode,
        read: None,
    },
    nested!(Reasoning, "budget", "reasoning.budget", reasoning.budget: ReasoningBudget),
    nested!(Reasoning, "preserve", "reasoning.preserve", reasoning.preserve: bool),
    // A named set of defaults has no option of its own: `runtime_modes::overlay` expands it into
    // the fields below before the render, so one that gets here was not expanded and is refused.
    Cell {
        knob: Knob::Sampling,
        field: "preset",
        name: "sampling.preset",
        show: |_, profile| {
            profile
                .sampling
                .as_ref()
                .and_then(|sampling| sampling.preset.clone())
                .into_iter()
                .collect()
        },
        take: |_, _| false,
        clear: |_| {},
        read: None,
    },
    nested!(Sampling, "temperature", "sampling.temperature", sampling.temperature: String as Decimal),
    nested!(Sampling, "top_k", "sampling.top_k", sampling.top_k: String as Decimal),
    nested!(Sampling, "top_p", "sampling.top_p", sampling.top_p: String as Decimal),
    nested!(Sampling, "min_p", "sampling.min_p", sampling.min_p: String as Decimal),
    nested!(Sampling, "repeat_penalty", "sampling.repeat_penalty", sampling.repeat_penalty: String as Decimal),
    nested!(Sampling, "presence_penalty", "sampling.presence_penalty", sampling.presence_penalty: String as Decimal),
    nested!(Sampling, "frequency_penalty", "sampling.frequency_penalty", sampling.frequency_penalty: String as Decimal),
    // Whether the projector is loaded is the adapter's: it owns the row's `mmproj`.
    Cell {
        knob: Knob::Vision,
        field: "projector",
        name: "vision.projector",
        show: |_, _| Vec::new(),
        take: |profile, word| {
            VisionProjector::parse(word).is_some_and(|projector| {
                profile
                    .vision
                    .get_or_insert_with(Default::default)
                    .projector = Some(projector);
                true
            })
        },
        clear: |profile| {
            if let Some(vision) = profile.vision.as_mut() {
                vision.projector = None;
            }
        },
        read: Some(|profile| {
            let vision = profile.vision.as_ref();
            vision
                .and_then(|vision| vision.projector.as_ref())
                .iter()
                .map(|p| p.spell())
                .collect()
        }),
    },
    top!(MaxOutputTokens, "tokens", "max_output_tokens", max_output_tokens: TokenLimit),
    top!(PrefillChunk, "tokens", "prefill_chunk", prefill_chunk: u32),
    nested!(Rope, "scaling", "rope.scaling", rope.scaling: RopeScaling),
    nested!(Rope, "scale", "rope.scale", rope.scale: String as Decimal),
    nested!(Rope, "original_context", "rope.original_context", rope.original_context: u32),
];

/// The cell of the declared field `knob`.`field`, if the profile has a place for it.
pub(super) fn cell_of(knob: Knob, field: &str) -> Option<&'static Cell> {
    CELLS
        .iter()
        .find(|cell| (cell.knob, cell.field) == (knob, field))
}

/// The name the catalog gives the place of the profile that the field `knob`.`field` writes, `None`
/// when the profile has no place for it. A front end that lists the fields a person may edit names
/// them as the catalog does, and `lift` refuses an edit of a field this answers `None` for.
pub(crate) fn profile_name(knob: Knob, field: &str) -> Option<&'static str> {
    cell_of(knob, field).map(|cell| cell.name)
}

/// The arguments that write `word` on the field `decl` declares: the first spelling of its flag
/// and the engine's word, or for a flag that stands alone the spelling of `on` or of `off` (no
/// argument where the engine has none, because that is its default). `None` when the engine has
/// no spelling for the word.
pub(super) fn tokens_of(decl: &KnobDecl, word: &str) -> Option<Vec<String>> {
    let tokens = plain_tokens_of(decl, word)?;
    // A word of the engine's own command line travels behind the wrapper, one occurrence each.
    Some(match decl.wrapper {
        Some(wrapper) => tokens
            .into_iter()
            .flat_map(|token| [wrapper.to_owned(), token])
            .collect(),
        None => tokens,
    })
}

/// [`tokens_of`] before a wrapper carries the words.
fn plain_tokens_of(decl: &KnobDecl, word: &str) -> Option<Vec<String>> {
    let written = decl.engine_word(word);
    let spelling = |spellings: &[&str]| spellings.first().map(ToString::to_string);
    if decl.unspellable.contains(&word) {
        return None;
    }
    if written.is_empty() {
        return Some(Vec::new());
    }
    if decl.value == ValueRule::Flag {
        return match written {
            "on" => Some(spelling(decl.flags).into_iter().collect()),
            "off" => Some(spelling(decl.off).into_iter().collect()),
            _ => None,
        };
    }
    Some(
        spelling(decl.flags)
            .into_iter()
            .chain([written.to_owned()])
            .collect(),
    )
}

/// The typed knobs of `profile` (the row `model`'s) as the arguments of the engine `spec`, in the
/// order it declares its fields, and a note for each knob that the raw arguments `raw` state as
/// well (they come later in the command). A typed value the engine has no field for is refused,
/// and so is a projector switched off next to a projector in `raw`. The profile is the effective
/// one: a `sampling.preset` is expanded before this (`runtime_modes::overlay::effective_profile`),
/// and one that is still there is refused as a knob the engine has no option for.
pub(crate) fn typed_row(
    spec: &EngineSpec,
    model: &str,
    profile: &Profile,
    raw: &[String],
) -> Result<TypedRow, LaunchError> {
    typed_row_under(spec, model, profile, raw, &[])
}

/// [`typed_row`] for a launch whose request carries the arguments `request` (a runtime mode's
/// among them). The request beats the row: a field that `request` states through one of its
/// carriers (the `preserve_thinking` key of `--chat-template-kwargs`, for the thinking history) is
/// not written, so the command carries the request's value alone. A typed value the engine has no
/// spelling for is refused all the same.
pub(crate) fn typed_row_under(
    spec: &EngineSpec,
    model: &str,
    profile: &Profile,
    raw: &[String],
    request: &[String],
) -> Result<TypedRow, LaunchError> {
    let mut row = TypedRow::default();
    let mut typed: Vec<(Knob, &'static str)> = Vec::new();
    for decl in spec.knobs {
        let shadowed = carrier_stated(decl, request, false).is_some();
        let own = CELLS
            .iter()
            .filter(|cell| (cell.knob, cell.field) == (decl.knob, decl.field));
        for cell in own {
            let words = (cell.show)(spec, profile);
            for word in &words {
                let written =
                    tokens_of(decl, word).ok_or_else(|| unsupported(spec, model, cell))?;
                row.args.extend(written.into_iter().filter(|_| !shadowed));
            }
            // What the profile holds counts for a note, not only what is written: the ceiling is
            // the adapter's option and a raw one beats the typed figure all the same. (llama.cpp's
            // `-c` is dropped by the adapter, not overridden.)
            let slot_state = decl.knob == Knob::Slots && decl.field != "context";
            let held = if slot_state {
                cell.state(spec, profile)
            } else {
                words
            };
            if !held.is_empty() && !shadowed {
                typed.push((decl.knob, decl.field));
            }
        }
    }
    refuse_fields_without_option(spec, model, profile)?;
    refuse_projector_off(spec, model, profile, raw)?;
    row.notes = raw_overrides(spec, &typed, raw);
    Ok(row)
}

/// A typed field the engine declares no option for is refused by name.
fn refuse_fields_without_option(
    spec: &EngineSpec,
    model: &str,
    profile: &Profile,
) -> Result<(), LaunchError> {
    let declared = |cell: &Cell| {
        spec.knobs
            .iter()
            .any(|decl| (decl.knob, decl.field) == (cell.knob, cell.field))
    };
    match CELLS
        .iter()
        .find(|cell| !declared(cell) && !(cell.show)(spec, profile).is_empty())
    {
        Some(cell) => Err(unsupported(spec, model, cell)),
        None => Ok(()),
    }
}

/// A projector switched off is refused where the engine has no option that loads one, and next to
/// the raw option that does. Where the projector loads only with such an option and the row's
/// arguments do not state it, the profile says what already is.
fn refuse_projector_off(
    spec: &EngineSpec,
    model: &str,
    profile: &Profile,
    raw: &[String],
) -> Result<(), LaunchError> {
    let projector_off = profile
        .vision
        .as_ref()
        .and_then(|vision| vision.projector.as_ref())
        == Some(&VisionProjector::Off);
    if !projector_off {
        return Ok(());
    }
    if projector_loaders(spec).next().is_none() {
        return Err(LaunchError::TypedKnobUnsupported {
            model: model.to_owned(),
            family: spec.label,
            field: "vision.projector".to_owned(),
        });
    }
    match loads_projector(spec, raw) {
        Some(option) => Err(LaunchError::TypedConflictsWithRaw {
            model: model.to_owned(),
            field: "vision.projector".to_owned(),
            option: option.to_owned(),
        }),
        None => Ok(()),
    }
}

/// The refusal of a typed knob the engine has no option for, or no spelling of the value.
fn unsupported(spec: &EngineSpec, model: &str, cell: &Cell) -> LaunchError {
    LaunchError::TypedKnobUnsupported {
        model: model.to_owned(),
        family: spec.label,
        field: cell.name.to_owned(),
    }
}

/// Whether every typed value is in the domain of the option that writes it: the `ValueRule` of
/// the knob row, judged on the engine's own word (`mtp` is `draft-mtp`), for a launch that
/// serves `context` tokens. The raw arguments of a row are not judged: they launch or not on
/// the engine's say. A flag that stands alone takes no value, and a word the engine leaves out
/// (an empty one) takes none either.
pub(crate) fn check_values(
    spec: &EngineSpec,
    model: &str,
    profile: &Profile,
    context: u32,
) -> Result<(), LaunchError> {
    let valued = spec
        .knobs
        .iter()
        .filter(|decl| decl.value != ValueRule::Flag);
    let refused = valued
        .flat_map(|decl| {
            let cells = CELLS
                .iter()
                .filter(move |cell| (cell.knob, cell.field) == (decl.knob, decl.field));
            cells.flat_map(move |cell| {
                let words = cell.state(spec, profile);
                words.into_iter().map(move |word| (decl, cell, word))
            })
        })
        .find_map(|(decl, cell, word)| {
            let written = decl.engine_word(&word);
            let in_domain = written.is_empty()
                || decl.unspellable.contains(&word.as_str())
                || decl.value.accepts(written, context);
            (!in_domain).then(|| LaunchError::TypedValueRefused {
                model: model.to_owned(),
                family: spec.label,
                field: cell.name.to_owned(),
                value: written.to_owned(),
                accepted: decl.describe_typed(),
            })
        });
    refused.map_or(Ok(()), Err)
}

/// The fields of the Vision knob that load the projector: the projector's own option (llama.cpp's
/// `--mmproj`) or the switch that turns vision on (the `--vision` of Strata and NInfer, whose
/// projector is the row's `mmproj` or part of the weights). Without one the engine has no
/// projector to switch off.
fn projector_loaders(spec: &EngineSpec) -> impl Iterator<Item = &'static KnobDecl> + '_ {
    spec.knobs
        .iter()
        .filter(|decl| decl.knob == Knob::Vision && ["projector", "enabled"].contains(&decl.field))
}

/// The option of `raw` that loads the vision projector, if it has one. A projector switched off in
/// the profile contradicts it.
fn loads_projector(spec: &EngineSpec, raw: &[String]) -> Option<&'static str> {
    let readings = read_source(spec, raw, KnobSource::Raw);
    projector_loaders(spec)
        .find(|decl| {
            readings
                .iter()
                .any(|reading| (reading.knob, reading.field) == (decl.knob, decl.field))
        })
        .and_then(|decl| decl.flags.first().copied())
}

/// A note for each knob with a typed field that `raw` states too.
fn raw_overrides(
    spec: &EngineSpec,
    typed: &[(Knob, &'static str)],
    raw: &[String],
) -> Vec<PrecedenceNote> {
    let mut notes: Vec<PrecedenceNote> = Vec::new();
    for reading in read_source(spec, raw, KnobSource::Raw) {
        let note = PrecedenceNote::RawOverridesTyped { knob: reading.knob };
        if typed.contains(&(reading.knob, reading.field)) && !notes.contains(&note) {
            notes.push(note);
        }
    }
    notes
}

/// What a launch states about the subject of a condition, as the values that count.
fn stated(readings: &[Reading], args: &[String], subject: Subject) -> Vec<String> {
    match subject {
        Subject::Field(knob, field) => readings
            .iter()
            .filter(|reading| (reading.knob, reading.field) == (knob, field))
            .map(|reading| reading.value.clone())
            .collect(),
        // An option no row lists: the last occurrence counts, and a flag with nothing after it
        // states an empty value.
        Subject::Raw(flags) => option_occurrences(args, flags)
            .last()
            .map(|(_, value)| value.unwrap_or_default().to_owned())
            .into_iter()
            .collect(),
    }
}

fn number(value: &str) -> Option<u64> {
    value.parse().ok()
}

impl Test {
    /// Whether `values`, what a launch states, pass the test. The last value is the one that
    /// counts, except for [`Test::Item`], which reads them all.
    fn passes(self, values: &[String]) -> bool {
        let last = values.last().map(String::as_str);
        match self {
            Self::Set => last.is_some(),
            Self::In(words) => last.is_some_and(|value| words.contains(&value)),
            Self::NotIn(words) => last.is_some_and(|value| !words.contains(&value)),
            Self::Item(words) => {
                !names_no_speculation(values)
                    && values
                        .iter()
                        .any(|value| items(value).any(|item| words.contains(&item)))
            }
            Self::Never(words) => last.is_none_or(|value| !words.contains(&value)),
            Self::Above(limit) => last.and_then(number).is_some_and(|value| value > limit),
        }
    }
}

/// The items of one stated comma list, as the engine reads them: each is trimmed.
fn items(value: &str) -> impl Iterator<Item = &str> {
    value.split(',').map(str::trim)
}

/// The word a `--spec-type` list states for no speculation.
const NO_SPECULATION: &str = "none";

/// Whether any of the lists a launch states names no speculation: the engine's own parse of
/// `--spec-type` answers the empty set for a list naming `none`, whatever else the list names
/// (`parse_spec_types` in llama.cpp's `common/speculative.cpp`), so such a launch asks for
/// nothing of any type and a rule that reads items sees none.
fn names_no_speculation(values: &[String]) -> bool {
    values
        .iter()
        .any(|value| items(value).any(|item| item == NO_SPECULATION))
}

/// The readings and arguments a rule is judged over.
struct Launch<'a> {
    readings: &'a [Reading],
    args: &'a [String],
    context: u32,
}

impl Launch<'_> {
    fn holds(&self, cond: &Cond) -> bool {
        cond.test
            .passes(&stated(self.readings, self.args, cond.subject))
    }

    /// What the launch states about the subject of a condition, as `field = value`.
    fn describe(&self, cond: &Cond) -> String {
        let values = stated(self.readings, self.args, cond.subject);
        let label = match cond.subject {
            Subject::Field(knob, field) => format!("{}.{field}", knob.name()),
            Subject::Raw(flags) => flags.first().copied().unwrap_or_default().to_owned(),
        };
        match values.last() {
            Some(value) => format!("{label} = {value}"),
            None => format!("{label} unset"),
        }
    }

    fn pair(&self, a: &Cond, b: &Cond) -> String {
        format!("{}; {}", self.describe(a), self.describe(b))
    }

    /// The number a field states.
    fn count(&self, knob: Knob, field: &'static str) -> Option<u64> {
        let values = stated(self.readings, self.args, Subject::Field(knob, field));
        values.last().and_then(|value| number(value))
    }

    fn bound(&self, bound: Bound) -> Option<u64> {
        match bound {
            Bound::Value(value) => Some(value),
            Bound::Context => Some(u64::from(self.context)),
            Bound::Field(knob, field) => self.count(knob, field),
        }
    }
}

/// The finding for `rule` when the launch breaks it.
fn violation(launch: &Launch<'_>, rule: &Rule) -> Option<Finding> {
    let detail = match rule {
        Rule::Requires { when, needs, .. }
        | Rule::Implies {
            when, then: needs, ..
        } => (launch.holds(when) && !launch.holds(needs)).then(|| launch.pair(when, needs)),
        Rule::Excludes { a, b, .. } => {
            (launch.holds(a) && launch.holds(b)).then(|| launch.pair(a, b))
        }
        Rule::Range { .. } => range_violation(launch, rule),
        Rule::ObservesRawFlag {
            flag, reads, with, ..
        } => {
            let raw = Cond::raw(flag, *reads);
            (launch.holds(&raw) && launch.holds(with)).then(|| launch.pair(&raw, with))
        }
    }?;
    Some(Finding {
        rule: rule.id(),
        why: rule.why(),
        detail,
    })
}

/// What a range rule says of the value the launch states: out of bounds or off the multiple.
fn range_violation(launch: &Launch<'_>, rule: &Rule) -> Option<String> {
    let Rule::Range {
        knob,
        field,
        when,
        min,
        max,
        below,
        multiple_of,
        ..
    } = rule
    else {
        return None;
    };
    let value = launch.count(*knob, field)?;
    if when.as_ref().is_some_and(|cond| !launch.holds(cond)) {
        return None;
    }
    let low = min
        .and_then(|bound| launch.bound(bound))
        .is_some_and(|min| value < min);
    let high = max
        .and_then(|bound| launch.bound(bound))
        .is_some_and(|max| if *below { value >= max } else { value > max });
    let off = multiple_of.is_some_and(|step| value % step != 0);
    (low || high || off).then(|| format!("{}.{field} = {value}", knob.name()))
}

/// What the readings and arguments of a launch state for the subject of `cond`: the value that
/// counts, the last one, and `None` when nothing states it. The file rules (`launch::file_rules`)
/// read a launch through the same `stated` the rules of the engine are judged with.
pub(crate) fn states(readings: &[Reading], args: &[String], cond: &Cond) -> Option<String> {
    stated(readings, args, cond.subject).last().cloned()
}

/// Whether `cond` holds over the readings and arguments of a launch, as `violation` judges it. A
/// condition reads a field's values and never a bound, so the launch judged here carries no
/// context.
pub(crate) fn holds(readings: &[Reading], args: &[String], cond: &Cond) -> bool {
    Launch {
        readings,
        args,
        context: 0,
    }
    .holds(cond)
}

/// The rules of `spec` that a launch breaks.
fn findings(spec: &EngineSpec, launch: &Launch<'_>) -> Vec<Finding> {
    spec.rules
        .iter()
        .filter_map(|rule| violation(launch, rule))
        .collect()
}

/// The rules of the engine that the readings of a launch break. What the row's raw arguments, the
/// preset and the request state gives the findings, warnings that change nothing. A rule that
/// holds only because of a typed knob (it does not hold over the readings without the profile's)
/// refuses the launch: the profile is the one place an invalid value is stopped before anything
/// starts.
pub(crate) fn judge(
    spec: &EngineSpec,
    readings: &[Reading],
    args: &[String],
    context: u32,
) -> Result<Vec<Finding>, Finding> {
    let args = as_read(spec, args);
    let args = &args[..];
    let all = Launch {
        readings,
        args,
        context,
    };
    let untyped: Vec<Reading> = readings
        .iter()
        .filter(|reading| reading.source != KnobSource::Row)
        .cloned()
        .collect();
    let without = Launch {
        readings: &untyped,
        args,
        context,
    };
    let warned = findings(spec, &without);
    let broken = findings(spec, &all);
    match broken.into_iter().find(|finding| !warned.contains(finding)) {
        Some(typed) => Err(typed),
        None => Ok(warned),
    }
}

/// The refusal of the launch of `model` for a rule only its typed knobs break.
pub(crate) fn rule_refusal(spec: &EngineSpec, model: &str, broken: Finding) -> LaunchError {
    LaunchError::TypedRuleViolated {
        model: model.to_owned(),
        family: spec.label,
        rule: broken.rule,
        why: broken.why,
        detail: broken.detail,
    }
}

/// Whether `profile`, the effective typed profile of the row `model` (its `sampling.preset`
/// expanded, `runtime_modes::overlay::effective_profile`), can launch on the engine `spec`, judged
/// from the row alone (with the arguments of the preset a launch takes by default): the knobs the
/// engine has no option for, the values its options do not take, and the rules its typed knobs
/// break. It is what the catalog is checked with when it loads, so that a row that cannot
/// launch is an error of the file, naming the model, and not a surprise of a later start.
pub(crate) fn check_profile(
    spec: &EngineSpec,
    model: &ModelConfig,
    profile: &Profile,
    preset: &[String],
) -> Result<(), LaunchError> {
    // A figure bounded by the memory follows it, as the launch renders it.
    let (profile, _) = follow_memory(spec, profile, model.context);
    let typed = typed_row(spec, &model.key, &profile, &model.args)?;
    check_values(spec, &model.key, &profile, model.context)?;
    let sources = Sources {
        typed_row: &typed.args,
        row_args: &model.args,
        row_keys: RowKeys {
            context: Some(model.context),
            mmproj: None,
        },
        preset,
        ..Sources::default()
    };
    let merged = merge(spec, &sources);
    let mut args = typed.args.clone();
    args.extend(model.args.iter().chain(preset).cloned());
    judge(spec, &merged.readings, &args, model.context)
        .map(drop)
        .map_err(|broken| rule_refusal(spec, &model.key, broken))
}
