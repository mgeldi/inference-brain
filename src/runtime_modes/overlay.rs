//! The typed form of a runtime mode, and the sampling presets that expand from it.
//!
//! A row of a mode table (`ModeProfile`) says in launch arguments how the model reasons and how it
//! samples. [`ModeOverlay`] says the same in the words of the typed profile (`reasoning`,
//! `sampling`): it is read from the row, so a temperature or a history policy is written in one
//! place, and the tables stay the data. What the typed profile has no field for (the budget
//! message, the reasoning effort in the template kwargs, `--dry-multiplier`, `--mirostat`) stays in
//! the table and in the arguments a mode launches with.
//!
//! `sampling.preset = "<profile>-<mode>"` (`qwen-coding`, `qwen38-deep`, `qwen40b-thinking`) names
//! the sampling half of one overlay. The names are a namespace of their own: they are never looked
//! up in the launch presets of `[presets]`, and a name that is not one of them is refused with the
//! names that are. A profile the catalog declared as data is in the namespace of the row that names
//! it, by the same construction: `<profile>-<mode>` of its own rows (T-096). [`effective_profile`]
//! is the profile an adapter renders: the row's own with its preset replaced by the values it
//! names, wherever the typed profile leaves a field unset (a typed field next to the preset
//! overrides it, field by field). Only the sampling fields the engine has an option for are
//! written. A value it has no option for is dropped when it is the neutral one of its field
//! (`SamplingField::neutral`: no penalty, no filter) and refused otherwise, as an explicit field
//! would be; an engine with an option for none refuses the preset.
//!
//! A leaf of the catalog and of the backend adapters: it names `backend_kind`, `config` and
//! `launch`.

use super::{
    DEFAULT_REASONING_BUDGET, FREQUENCY_PENALTY, History, MIN_P, Mode, REPEAT_PENALTY, Reasoning,
    TOP_K, rows, table,
};
use crate::backend_kind::engine::EngineSpec;
use crate::backend_kind::knobs::Knob;
use crate::config::schema_v2::{self, ReasoningBudget, ReasoningMode, Sampling};
use crate::config::{BuiltInProfile, Profile, RuntimeModeProfile};
use crate::launch::LaunchError;
use std::borrow::Cow;

/// What a mode says of the model, as typed knobs: how it reasons and how it samples.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ModeOverlay {
    /// The reasoning switch, the budget of a row that fixes one, and the thinking-history policy.
    pub(crate) reasoning: schema_v2::Reasoning,
    pub(crate) sampling: Sampling,
}

impl ModeOverlay {
    /// The overlay of `row`. `preserve` is the history policy of the request; a row that fixes its
    /// own ignores it, and one that leaves it to the request keeps the history when it says
    /// nothing.
    pub(super) fn of(row: Mode<'_>, preserve: Option<bool>) -> Self {
        let fixed = row.history() != History::FromRequest;
        let decimal = |text: &str| Some(text.to_owned());
        Self {
            reasoning: schema_v2::Reasoning {
                mode: Some(match row.reasoning() {
                    Reasoning::On => ReasoningMode::On,
                    Reasoning::Off => ReasoningMode::Off,
                }),
                budget: fixed.then(|| budget_of(row.reasoning())),
                preserve: Some(row.history().kept(preserve)),
            },
            sampling: Sampling {
                preset: None,
                temperature: decimal(row.temperature()),
                top_k: decimal(TOP_K),
                top_p: decimal(row.top_p()),
                min_p: decimal(MIN_P),
                repeat_penalty: decimal(REPEAT_PENALTY),
                presence_penalty: decimal(row.presence_penalty()),
                frequency_penalty: decimal(FREQUENCY_PENALTY),
            },
        }
    }
}

/// The budget a row with a fixed history closes with: the default one when it reasons, none when
/// it does not.
fn budget_of(reasoning: Reasoning) -> ReasoningBudget {
    match reasoning {
        Reasoning::On => DEFAULT_REASONING_BUDGET.parse().map_or_else(
            |_| ReasoningBudget::Other(DEFAULT_REASONING_BUDGET.to_owned()),
            ReasoningBudget::Tokens,
        ),
        Reasoning::Off => ReasoningBudget::Tokens(0),
    }
}

/// Every sampling preset: its name, `<profile>-<mode>`, and the row it expands from. The built-in
/// tables are every row's namespace; a profile the catalog declared as data adds its own rows for
/// the row that names it, which is what keeps the namespace of a data profile whole (T-096,
/// R-T096-2).
fn presets(own: Option<&RuntimeModeProfile>) -> Vec<(String, Mode<'_>)> {
    let built_in = BuiltInProfile::ALL.iter().flat_map(|profile| {
        table(*profile).iter().filter_map(move |row| {
            let mode = Mode::built_in(row);
            mode.name()
                .map(|name| (format!("{}-{}", profile.as_str(), name), mode))
        })
    });
    let declared = own.into_iter().flat_map(|profile| {
        rows(profile).into_iter().filter_map(move |row| {
            row.name()
                .map(|name| (format!("{}-{}", profile.word(), name), row))
        })
    });
    built_in.chain(declared).collect()
}

/// One sampling preset of a model's runtime-mode profile, in the words the window lists: the name
/// `sampling.preset` takes, and the values it states.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct SamplingSet {
    /// `<profile>-<mode>`: the name the catalog writes.
    pub(crate) name: String,
    /// The sampling fields the set states, by the name the knob rows give them, in table order.
    pub(crate) values: Vec<(&'static str, String)>,
}

/// The sampling presets of the profile `profile`: one per mode of its table, so the sets a model
/// of this family is meant to run with, and not the whole namespace. A profile that was never
/// resolved has none.
pub(crate) fn sampling_sets(profile: &RuntimeModeProfile) -> Vec<SamplingSet> {
    rows(profile)
        .into_iter()
        .filter_map(|row| {
            let name = format!("{}-{}", profile.word(), row.name()?);
            let mut sampling = ModeOverlay::of(row, None).sampling;
            let values = FIELDS
                .iter()
                .filter_map(|field| {
                    (field.slot)(&mut sampling)
                        .take()
                        .map(|value| (field.name, value))
                })
                .collect();
            Some(SamplingSet { name, values })
        })
        .collect()
}

/// The sampling values the preset `name` stands for, if it is one.
fn sampling_preset(name: &str, own: Option<&RuntimeModeProfile>) -> Option<Sampling> {
    presets(own)
        .into_iter()
        .find(|(known, _)| known == name)
        .map(|(_, row)| ModeOverlay::of(row, None).sampling)
}

/// A field of the sampling table: the name the knob rows give it, where it sits in [`Sampling`],
/// and the value that states nothing (no penalty, no filter), if it has one. A preset value an
/// engine has no option for is dropped when it is the neutral one and refused otherwise.
struct SamplingField {
    name: &'static str,
    slot: fn(&mut Sampling) -> &mut Option<String>,
    neutral: Option<f64>,
}

impl SamplingField {
    /// Whether `value` is the one that states nothing for this field.
    fn is_neutral(&self, value: &str) -> bool {
        match (value.parse::<f64>(), self.neutral) {
            (Ok(number), Some(neutral)) => number.total_cmp(&neutral).is_eq(),
            _ => false,
        }
    }
}

const fn field(
    name: &'static str,
    slot: fn(&mut Sampling) -> &mut Option<String>,
    neutral: Option<f64>,
) -> SamplingField {
    SamplingField {
        name,
        slot,
        neutral,
    }
}

const FIELDS: [SamplingField; 7] = [
    field("temperature", |sampling| &mut sampling.temperature, None),
    field("top_k", |sampling| &mut sampling.top_k, None),
    field("top_p", |sampling| &mut sampling.top_p, None),
    field("min_p", |sampling| &mut sampling.min_p, Some(0.0)),
    field(
        "repeat_penalty",
        |sampling| &mut sampling.repeat_penalty,
        Some(1.0),
    ),
    field(
        "presence_penalty",
        |sampling| &mut sampling.presence_penalty,
        Some(0.0),
    ),
    field(
        "frequency_penalty",
        |sampling| &mut sampling.frequency_penalty,
        Some(0.0),
    ),
];

/// Whether the engine `spec` has an option for the sampling field `field`.
fn has_option(spec: &EngineSpec, field: &str) -> bool {
    spec.knobs
        .iter()
        .any(|decl| decl.knob == Knob::Sampling && decl.field == field)
}

/// The expansion of the preset `name` for the row `model` on the engine `spec`.
struct Expansion<'a> {
    spec: &'a EngineSpec,
    model: &'a str,
    name: &'a str,
}

impl Expansion<'_> {
    /// Moves the preset's value for `field` into `typed`, unless `typed` states the field itself
    /// (it wins) or the engine has no option for it. A value the engine cannot write is dropped
    /// when it is the neutral one and refused otherwise, as an explicit field would be.
    fn fill(
        &self,
        field: &SamplingField,
        typed: &mut Sampling,
        preset: &mut Sampling,
    ) -> Result<(), LaunchError> {
        let Some(value) = (field.slot)(preset).take() else {
            return Ok(());
        };
        if (field.slot)(typed).is_some() {
            return Ok(());
        }
        if has_option(self.spec, field.name) {
            *(field.slot)(typed) = Some(value);
            return Ok(());
        }
        if field.is_neutral(&value) {
            return Ok(());
        }
        Err(LaunchError::SamplingPresetUnrenderable {
            model: self.model.to_owned(),
            family: self.spec.label,
            preset: self.name.to_owned(),
            field: field.name,
            value,
        })
    }
}

/// The profile of the row `model` that an adapter of `spec` renders: `profile` itself, unless it
/// names a sampling preset, and then a copy with the preset's values in the sampling fields it
/// leaves unset. The name is refused when it is none of the known ones, when the engine has an
/// option for none of the fields, and when it states a value that the engine has no option for
/// and that is not the neutral one of its field.
pub(crate) fn effective_profile<'a>(
    spec: &EngineSpec,
    model: &str,
    profile: &'a Profile,
    own: Option<&RuntimeModeProfile>,
) -> Result<Cow<'a, Profile>, LaunchError> {
    let Some(name) = profile.sampling.as_ref().and_then(|s| s.preset.as_deref()) else {
        return Ok(Cow::Borrowed(profile));
    };
    let Some(mut preset) = sampling_preset(name, own) else {
        let known: Vec<String> = presets(own).into_iter().map(|(known, _)| known).collect();
        return Err(LaunchError::UnknownSamplingPreset {
            model: model.to_owned(),
            name: name.to_owned(),
            known: known.join(", "),
        });
    };
    if !FIELDS.iter().any(|field| has_option(spec, field.name)) {
        return Err(LaunchError::TypedKnobUnsupported {
            model: model.to_owned(),
            family: spec.label,
            field: "sampling.preset".to_owned(),
        });
    }
    let expansion = Expansion { spec, model, name };
    let mut sampling = profile.sampling.clone().unwrap_or_default();
    for field in &FIELDS {
        expansion.fill(field, &mut sampling, &mut preset)?;
    }
    sampling.preset = None;
    Ok(Cow::Owned(Profile {
        sampling: Some(sampling),
        ..profile.clone()
    }))
}
