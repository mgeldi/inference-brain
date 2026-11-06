//! The view a front end renders from a recipe: the same values, in the words the format insists on.
//!
//! Three things a screen must not be able to get wrong, and so are built here and not in the
//! window: the **provenance is always there** next to the values (`ProvenanceView::line` carries
//! the date, the hardware, the engine and its revision and the method in one line); a **measurement
//! is labelled as a measurement** and never as a guarantee (`MeasurementView::guaranteed` is false
//! for every recipe, and an unstated status reads as an example); and a **needs-build mark** says
//! whether the upstream fallback is there (`RequirementView::words`).
//!
//! Every field is a value the loader has already accepted: the types are serialised as they are
//! read by `desktop/ui/src/api/recipes.ts`, which is their other half.

use super::types::{Knobs, Recipe, RecipeStatus};
use serde::{Deserialize, Serialize};

/// The join of the provenance line, and of the words of a build mark.
const SEPARATOR: &str = " · ";

/// One knob as the window shows it: the key the file uses, and the value as written.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct KnobView {
    pub key: String,
    pub value: String,
}

/// The provenance, whole, with the one line that carries it beside the values.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProvenanceView {
    pub measured_on: String,
    pub hardware: String,
    pub backend_revision: String,
    pub method: String,
    /// The card the measurement is for, when the recipe states it: what auto-fit compares with.
    pub vram_mib: Option<u64>,
    /// How many cards the measurement used, when the recipe states it. With `vram_mib` and
    /// `ram_mib` it is the machine as numbers, which a window words in its own language.
    #[serde(default)]
    pub gpu_count: Option<u32>,
    /// The system memory of the measured machine in MiB, when the recipe states it.
    #[serde(default)]
    pub ram_mib: Option<u64>,
    /// The four parts in one line, for a card footer.
    pub line: String,
}

/// How the values came to be, and the label that must sit next to them.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct MeasurementView {
    /// The file's own status: `example` or `measured`.
    pub kind: String,
    /// The words that must be shown with the values.
    pub label: String,
    /// Always false: no recipe of this format guarantees anything on a machine it did not measure.
    pub guaranteed: bool,
}

/// A "needs build X" mark, with the upstream fallback beside it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RequirementView {
    pub build: String,
    pub reason: String,
    /// Whether the recipe states values that work on the upstream build.
    pub fallback_available: bool,
    /// Those values, empty when there is no fallback.
    pub fallback: Vec<KnobView>,
    /// The words beside the mark, so a screen cannot render the need without the fallback.
    pub words: String,
}

/// One recipe, as the window renders it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RecipeView {
    pub id: String,
    pub label: String,
    pub summary: String,
    /// The summary in German; empty where the recipe has none, and the window shows `summary`.
    #[serde(default)]
    pub summary_de: String,
    /// `example` or `measured`: what the values are, in the file's own words.
    pub status: String,
    /// The public model reference, `owner/name`.
    pub model: String,
    /// The artifact's name inside it, never a path.
    pub file: String,
    pub quant: String,
    /// The size of the file in bytes, when the recipe states it; `None` is "unknown", never an
    /// estimate from the quant.
    #[serde(default)]
    pub size_bytes: Option<u64>,
    pub backend: String,
    pub build: String,
    pub flavour: String,
    pub knobs: Vec<KnobView>,
    pub provenance: ProvenanceView,
    pub measurement: MeasurementView,
    pub requires: Vec<RequirementView>,
}

impl Recipe {
    /// The recipe as a view. The provenance table is there — the loader refused the file without
    /// it — so the view always carries it.
    pub fn view(&self) -> RecipeView {
        RecipeView {
            id: self.id.clone(),
            label: self.label.clone(),
            summary: self.summary.clone(),
            summary_de: self.summary_de.clone(),
            status: self.status.word().to_owned(),
            model: self.model.repo.clone(),
            file: self.model.file.clone(),
            quant: self.model.quant.clone(),
            size_bytes: self.model.size_bytes,
            backend: self.engine.backend.clone(),
            build: self.engine.build.clone(),
            flavour: self.engine.flavour.clone(),
            knobs: knobs_of(&self.knobs),
            provenance: self
                .provenance
                .as_ref()
                .map(provenance_of)
                .unwrap_or_default(),
            measurement: measurement_of(self.status),
            requires: self
                .requires
                .iter()
                .map(RequirementView::of)
                .collect::<Vec<_>>(),
        }
    }
}

impl RequirementView {
    fn of(need: &super::types::Requirement) -> Self {
        let fallback = knobs_of(&need.upstream_fallback);
        let words = if fallback.is_empty() {
            format!(
                "needs the {} build{SEPARATOR}no upstream fallback",
                need.build
            )
        } else {
            format!(
                "needs the {} build{SEPARATOR}upstream fallback available",
                need.build
            )
        };
        Self {
            build: need.build.clone(),
            reason: need.reason.clone(),
            fallback_available: !fallback.is_empty(),
            fallback,
            words: if need.reason.is_empty() {
                words
            } else {
                format!("{words} ({})", need.reason)
            },
        }
    }
}

fn knobs_of(knobs: &Knobs) -> Vec<KnobView> {
    knobs
        .entries()
        .into_iter()
        .map(|(key, value)| KnobView {
            key: key.to_owned(),
            value,
        })
        .collect::<Vec<_>>()
}

fn provenance_of(provenance: &super::types::Provenance) -> ProvenanceView {
    let parts = [
        provenance.measured_on.as_str(),
        provenance.hardware.as_str(),
        provenance.backend_revision.as_str(),
        provenance.method.as_str(),
    ];
    ProvenanceView {
        line: parts
            .iter()
            .filter(|part| !part.trim().is_empty())
            .map(|part| (*part).to_owned())
            .collect::<Vec<String>>()
            .join(SEPARATOR),
        measured_on: provenance.measured_on.clone(),
        hardware: provenance.hardware.clone(),
        backend_revision: provenance.backend_revision.clone(),
        method: provenance.method.clone(),
        vram_mib: provenance.vram_mib,
        gpu_count: provenance.gpu_count,
        ram_mib: provenance.ram_mib,
    }
}

fn measurement_of(status: RecipeStatus) -> MeasurementView {
    let label = match status {
        RecipeStatus::Example => "example values, not a measurement",
        RecipeStatus::Measured => "measured on one machine, not guaranteed on yours",
    };
    MeasurementView {
        kind: status.word().to_owned(),
        label: label.to_owned(),
        guaranteed: false,
    }
}
