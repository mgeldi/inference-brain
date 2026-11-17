//! How far the Memory slider of a model row may reach, as the preview answers it: the
//! `context_reach` member of [`super::preview::ProfilePreview`]. Start at [`reach_of`], and at
//! [`ContextReach`] for the wire.
//!
//! The figures are the library's, never the window's own arithmetic: the length the model's file
//! states (`trained_tokens`), how the launch's own rope words stand to the product (`row`), the
//! family of `pairs/context.toml` the row matched, and, where the table holds a `yarn` record for
//! the model on this engine, the stops past the trained length with the scale each writes, the
//! record's source and what an extended size comes with. The owner's rule is binding: an extension
//! is offered only on evidence; with none the window ends at the length the file states.
//!
//! All token figures are for one slot (one request), like `context_per_slot` and `max_context`.
//! The glue here is the row's repository and the gates of the three rope knobs; the decision is
//! `launch::context_reach::offer`. Pure: it reads nothing and writes nothing.

use serde::{Deserialize, Serialize};

use super::preview::KnobState;
use crate::config::ModelConfig;
use crate::launch::context_reach::{self, Basis, RopeRow};
use crate::launch::plan::LaunchPlan;
use crate::model_file::gguf::GgufFacts;

/// The three profile fields of the rope scaling: if the page cannot take a typed edit of one of
/// them, the slider cannot write the others either.
const ROPE_FIELDS: [&str; 3] = ["rope.scaling", "rope.scale", "rope.original_context"];

/// How the launch's own rope words stand to what the slider writes. A word this build does not
/// know is read as `custom` by the window.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReachRow {
    /// The launch states none of the three rope fields.
    None,
    /// It states exactly what the slider writes at one of its stops.
    Managed,
    /// Anything else: linear, another original length, another scale, a method with no scale.
    Custom,
}

/// Who vouches for the extension.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReachBasis {
    /// The model's makers state it.
    Maker,
    /// The engine's makers document the recipe for this model.
    Engine,
    /// A run recorded in this repository.
    Measured,
}

/// The word for `rope.scaling` an extension writes. Any other word: the window treats the
/// extension as absent.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReachMethod {
    Yarn,
}

/// The family of `pairs/context.toml` a row matched.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReachFamily {
    /// The family's id.
    pub id: String,
    /// The name the page shows.
    pub label: String,
    /// Whether the table holds a longer reach for this family on any engine. With `extension` null
    /// it says the limit is the engine's, not the model's.
    pub extends: bool,
}

/// One size past the trained length and the scale it runs at.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReachStop {
    /// The tokens of one slot.
    pub tokens: u64,
    /// The text for `rope.scale`: a whole number, the smallest power of two that covers the stop.
    pub scale: String,
}

/// An edit sent along with an extended size: a typed field and its value.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReachCompanion {
    /// The profile field, as the catalog writes it.
    pub field: String,
    /// The value, as the catalog writes it.
    pub value: String,
}

/// What the slider may write past the trained length for this model on this engine.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReachExtension {
    /// The value of `rope.scaling`.
    pub method: ReachMethod,
    /// The value of `rope.original_context`.
    pub original_context: u64,
    /// The last stop: the ceiling of the exact-size field.
    pub max_tokens: u64,
    /// The stops, ascending, each above `trained_tokens`.
    pub stops: Vec<ReachStop>,
    /// Who vouches for it: picks the sentence the window shows.
    pub basis: ReachBasis,
    /// Whether the source states the factor of the stops (`rope.scale`). `false`: it states only
    /// the reach, and the factor is worked out here: the window says so and credits no one with it.
    pub scale_stated: bool,
    /// The record's source, shown in the info bubble.
    pub source: String,
    /// Typed edits to send with an extended size; only the ones the row does not state.
    pub companions: Vec<ReachCompanion>,
}

/// How far a row's memory may reach. Left out of the preview when the model file states no length,
/// and the window then behaves as it did before this member.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ContextReach {
    /// The file's `context_length`, before any rope scaling: a stop above it is in the extended zone.
    pub trained_tokens: u64,
    /// How the launch's rope words stand to the product.
    pub row: ReachRow,
    /// The matched family of the table; `None` for a model the table knows nothing of.
    pub family: Option<ReachFamily>,
    /// What the slider may write past the trained length; `None` when there is no evidence for this
    /// model on this engine, when the engine has no typed rope fields, when one of the three rope
    /// knobs is locked, or when `row` is `custom`.
    pub extension: Option<ReachExtension>,
}

impl From<context_reach::ContextReach> for ContextReach {
    fn from(reach: context_reach::ContextReach) -> Self {
        Self {
            trained_tokens: reach.trained_tokens,
            row: match reach.row {
                RopeRow::None => ReachRow::None,
                RopeRow::Managed => ReachRow::Managed,
                RopeRow::Custom => ReachRow::Custom,
            },
            family: reach.family.map(|family| ReachFamily {
                id: family.id,
                label: family.label,
                extends: family.extends,
            }),
            extension: reach.extension.map(|extension| ReachExtension {
                method: ReachMethod::Yarn,
                original_context: extension.original_context,
                max_tokens: extension.max_tokens,
                stops: extension
                    .stops
                    .into_iter()
                    .map(|stop| ReachStop {
                        tokens: stop.tokens,
                        scale: stop.scale,
                    })
                    .collect(),
                basis: match extension.basis {
                    Basis::Maker => ReachBasis::Maker,
                    Basis::Engine => ReachBasis::Engine,
                    Basis::Measured => ReachBasis::Measured,
                },
                scale_stated: extension.scale_stated,
                source: extension.source,
                companions: extension
                    .companions
                    .into_iter()
                    .map(|companion| ReachCompanion {
                        field: companion.field.to_owned(),
                        value: companion.value,
                    })
                    .collect(),
            }),
        }
    }
}

/// The reach of `row` as `plan` launches it over `facts` (the file's metadata, or the header of a
/// model folder), judged by the shipped table. `knobs` are the states the page shows: a locked rope
/// knob takes the extension away. `None` when the file states no length.
pub(super) fn reach_of(
    row: &ModelConfig,
    plan: &LaunchPlan,
    facts: Option<&GgufFacts>,
    knobs: &[KnobState],
) -> Option<ContextReach> {
    let locked = knobs
        .iter()
        .any(|knob| ROPE_FIELDS.contains(&knob.name.as_str()) && knob.is_locked());
    let repo = row
        .source
        .as_ref()
        .map(|source| source.repo.as_str())
        .or(row.model_ref.as_deref());
    context_reach::offer(crate::product::context_table(), plan, facts?, repo, locked)
        .map(ContextReach::from)
}
