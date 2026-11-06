//! Auto-fit: what a recipe means on a card that is not the one it was measured on.
//!
//! A recipe states the device memory of the card behind its numbers (`provenance.vram_mib`) and the
//! context it was measured at. `Recipe::auto_fit` scales the context to a card with less memory —
//! by the ratio of the two, rounded down to a step a person writes, floored at `MIN_CONTEXT`, never
//! above what the recipe states — and asks for one slot on a card of less than half. It reports
//! every change in `lowered` and the reason in `notes`.
//!
//! What it does **not** do: invent a number for a card the recipe cannot speak to. A recipe with no
//! measured card, or a machine with no device memory to compare against, is not fitted: `fitted` is
//! false and the notes say which side is silent. The result is a fit, never a guarantee.

use super::types::{Knobs, Recipe};
use crate::product::types::HardwareInventory;
use crate::units::saturating_u32;
use serde::{Deserialize, Serialize};

/// The smallest context auto-fit leaves: below it the recipe is a different request.
const MIN_CONTEXT: u32 = 1024;
/// The step a lowered context is rounded down to, so the number shown is one a person writes.
const CONTEXT_STEP: u64 = 1024;

/// One value auto-fit changed, with the words to show next to it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Lowering {
    /// The knob's key, as the file writes it.
    pub key: String,
    /// The value the recipe states.
    pub from: String,
    /// The value auto-fit proposes.
    pub to: String,
    /// Why, in a sentence.
    pub why: String,
}

/// The answer to "what does this recipe mean on this machine?".
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AutoFit {
    /// Whether the recipe could be fitted at all: a recipe that states no measured card, on a
    /// machine that states no device memory, is not fitted.
    pub fitted: bool,
    /// The context of the fit, `None` when the recipe states none.
    pub context: Option<u32>,
    /// Every knob of the recipe with the fitted values written in.
    pub knobs: Knobs,
    /// What was lowered, in the order the notes speak of it.
    pub lowered: Vec<Lowering>,
    /// The whole reading, in words, for a front end to show beside the values.
    pub notes: Vec<String>,
}

impl Recipe {
    /// The recipe as it applies to `hardware`: this machine's largest GPU against the card the
    /// measurement was made on.
    pub fn auto_fit(&self, hardware: &HardwareInventory) -> AutoFit {
        let measured = self
            .provenance
            .as_ref()
            .and_then(|provenance| provenance.vram_mib);
        let target = hardware
            .gpu
            .iter()
            .filter_map(|device| device.memory_mib)
            .max();
        match (measured, target) {
            (Some(measured), Some(target)) => fit_onto(self, measured, target),
            _ => not_fitted(self, measured, target),
        }
    }
}

/// The fit onto a card of `target` Mib, measured on `measured` Mib. A card at least as large as
/// the measured one keeps every value; a smaller one is lowered, and said.
fn fit_onto(recipe: &Recipe, measured: u64, target: u64) -> AutoFit {
    let words = format!(
        "the recipe was measured on {measured} Mib of device memory; this machine has {target} Mib"
    );
    let mut fitted = recipe.knobs.clone();
    let mut lowered = Vec::new();
    lower_context(recipe, measured, target, &mut fitted, &mut lowered);
    lower_parallel(recipe, measured, target, &mut fitted, &mut lowered);
    let mut notes = if target >= measured && lowered.is_empty() {
        vec![format!("{words}: nothing is lowered")]
    } else {
        vec![words]
    };
    notes.extend(lowered.iter().map(|lowering| {
        format!(
            "{} {} -> {}: {}",
            lowering.key, lowering.from, lowering.to, lowering.why
        )
    }));
    AutoFit {
        fitted: true,
        context: fitted.context,
        knobs: fitted,
        lowered,
        notes,
    }
}

fn lower_context(
    recipe: &Recipe,
    measured: u64,
    target: u64,
    fitted: &mut Knobs,
    lowered: &mut Vec<Lowering>,
) {
    let Some(context) = recipe.knobs.context else {
        return;
    };
    let fits = fit_context(context, target, measured);
    if fits == context {
        return;
    }
    lowered.push(Lowering {
        key: "context".into(),
        from: context.to_string(),
        to: fits.to_string(),
        why: format!(
            "a context of {context} tokens was measured on {measured} Mib; {target} Mib fits {fits}"
        ),
    });
    fitted.context = Some(fits);
}

fn lower_parallel(
    recipe: &Recipe,
    measured: u64,
    target: u64,
    fitted: &mut Knobs,
    lowered: &mut Vec<Lowering>,
) {
    let Some(parallel) = recipe.knobs.parallel.filter(|value| *value > 1) else {
        return;
    };
    if target.saturating_mul(2) > measured {
        return;
    }
    lowered.push(Lowering {
        key: "parallel".into(),
        from: parallel.to_string(),
        to: "1".into(),
        why: format!(
            "{target} Mib is less than half the {measured} Mib the recipe was measured on, so the \
             card holds one slot"
        ),
    });
    fitted.parallel = Some(1);
}

/// A recipe that cannot be fitted: the values it states, unchanged, with the words that say why.
fn not_fitted(recipe: &Recipe, measured: Option<u64>, target: Option<u64>) -> AutoFit {
    let note = if measured.is_none() {
        "the recipe states no measured card, so it is not auto-fitted onto this machine"
    } else if target.is_none() {
        "this machine states no device memory, so the recipe is not auto-fitted onto it"
    } else {
        "the recipe is not auto-fitted"
    };
    AutoFit {
        fitted: false,
        context: None,
        knobs: recipe.knobs.clone(),
        lowered: Vec::new(),
        notes: vec![note.to_owned()],
    }
}

/// The context that fits: the measured one by the ratio of the cards, rounded down to
/// `CONTEXT_STEP`, floored at `MIN_CONTEXT` and never above what the recipe states.
fn fit_context(context: u32, target: u64, measured: u64) -> u32 {
    let scaled = u64::from(context)
        .saturating_mul(target)
        .checked_div(measured.max(1))
        .unwrap_or(u64::from(context));
    let rounded = scaled / CONTEXT_STEP * CONTEXT_STEP;
    saturating_u32(rounded.max(u64::from(MIN_CONTEXT)).min(u64::from(context)))
}
