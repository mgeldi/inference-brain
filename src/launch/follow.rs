//! A typed figure that follows the memory. Strata and PolyStrata bound two of their options by the
//! memory of a request: the default length of a reply is below it (`--default-max-tokens`), the
//! window of KV cache kept on the GPU is at most it (`--kv-resident`), and the engine refuses a
//! figure past that bound. A row whose memory moves (the window's Memory slider) would then be
//! refused at every size below its figures, so the typed figures (`max_output_tokens`,
//! `kv_resident`) are lowered to the bound when the launch is rendered: `min(figure, the largest
//! the engine takes for this memory)`. The profile keeps the figure the row states, the command
//! carries the lowered one, and the preview says which figures follow the memory.
//!
//! Which fields follow is data (`KnobDecl::follows_context`), the bound is the one of the field's
//! own value rule (`ValueRule::context_ceiling`), and only a typed figure is lowered: an argument
//! of the row is judged as written, as before, and a figure the row leaves unset is the engine's
//! own default and is never written. Start at `follow_memory`.
//!
//! The companion of `resolve`: it reads the cells of its table (`cell_of`) and `resolve` lowers the
//! figures it renders and checks through it, so the two depend on each other and neither is a leaf.
//! It names `backend_kind` and the profile.

use super::resolve::cell_of;
use crate::backend_kind::engine::EngineSpec;
use crate::backend_kind::knobs::Knob;
use crate::config::Profile;

/// One figure that was lowered to the memory: the declared field, the figure the profile states
/// and the figure the launch carries.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Followed {
    pub(crate) knob: Knob,
    pub(crate) field: &'static str,
    pub(crate) set: u32,
    pub(crate) effective: u32,
}

/// `profile` as a launch of the engine `spec` at `context` tokens carries it, and the figures that
/// were lowered to get there. A profile whose figures all fit, or an engine with no field that
/// follows the memory, comes back as it is with nothing lowered.
pub(crate) fn follow_memory(
    spec: &EngineSpec,
    profile: &Profile,
    context: u32,
) -> (Profile, Vec<Followed>) {
    let mut lowered = profile.clone();
    let mut followed = Vec::new();
    for decl in spec.knobs.iter().filter(|decl| decl.follows_context) {
        let (Some(cell), Some(ceiling)) = (
            cell_of(decl.knob, decl.field),
            decl.value.context_ceiling(context),
        ) else {
            continue;
        };
        let stated = cell.state(spec, profile);
        let set = stated.first().and_then(|word| word.parse::<u32>().ok());
        let Some(set) = set.filter(|set| *set > ceiling) else {
            continue;
        };
        if (cell.take)(&mut lowered, &ceiling.to_string()) {
            followed.push(Followed {
                knob: decl.knob,
                field: decl.field,
                set,
                effective: ceiling,
            });
        }
    }
    (lowered, followed)
}
