//! The two cells that speak for `reasoning.mode`: llama.cpp's `mode` (`--reasoning`) and the
//! `effort` of Strata and PolyStrata (`--reasoning-effort`, a level: `none`, `low`, `medium`,
//! `high`, `xhigh`). `resolve::CELLS` names the functions below; nothing else calls them.
//!
//! Two cells can speak for one place of the profile, and a cell that shows a value for an engine
//! that declares only its sibling would make the render refuse a row the engine can run. So
//! `effort_words` answers for an engine that declares `effort` and says nothing for any other, and
//! `mode_unless_effort` is the sibling that steps aside for it. The functions speak the profile's
//! words; the engine's own are the declaration's (`KnobDecl::words`: the profile's `off` is the
//! level `none`).
//!
//! The companion of `resolve`: its cells name these functions and these functions speak `resolve`'s
//! `Spell`, so the two depend on each other and neither is a leaf. It names `backend_kind` and the
//! profile.

use crate::backend_kind::engine::EngineSpec;
use crate::backend_kind::knobs::Knob;
use crate::config::Profile;
use crate::config::schema_v2::ReasoningMode;

use super::resolve::Spell;

/// Whether `spec` takes the thinking as an effort level.
fn takes_effort(spec: &EngineSpec) -> bool {
    spec.knobs
        .iter()
        .any(|decl| (decl.knob, decl.field) == (Knob::Reasoning, "effort"))
}

/// The word of `reasoning.mode` the profile states.
fn mode_words(profile: &Profile) -> Vec<String> {
    profile
        .reasoning
        .as_ref()
        .and_then(|reasoning| reasoning.mode.as_ref())
        .map(Spell::spell)
        .into_iter()
        .collect()
}

/// `reasoning.mode` for an engine that takes an effort level: the level, or `off`.
pub(super) fn effort_words(spec: &EngineSpec, profile: &Profile) -> Vec<String> {
    if takes_effort(spec) {
        mode_words(profile)
    } else {
        Vec::new()
    }
}

/// `reasoning.mode` for an engine that takes a mode: nothing for an engine that takes an effort
/// instead, which `effort_words` speaks for.
pub(super) fn mode_unless_effort(spec: &EngineSpec, profile: &Profile) -> Vec<String> {
    if takes_effort(spec) {
        Vec::new()
    } else {
        mode_words(profile)
    }
}

/// Sets `reasoning.mode` from a word of the profile.
pub(super) fn take_mode(profile: &mut Profile, word: &str) -> bool {
    match ReasoningMode::parse(word) {
        Some(mode) => {
            profile.reasoning.get_or_insert_with(Default::default).mode = Some(mode);
            true
        }
        None => false,
    }
}

/// Unsets `reasoning.mode`.
pub(super) fn clear_mode(profile: &mut Profile) {
    if let Some(reasoning) = profile.reasoning.as_mut() {
        reasoning.mode = None;
    }
}
