//! The opposite of a lift: a field that leaves the row. Every raw occurrence of its options goes
//! out of `args`, the profile's place for it is cleared, and the result says so as a write with no
//! words, which the catalog text turns into a key that is no longer there (`profile_edit`).
//!
//! The window's Memory slider needs it to go back below a model's trained length: the three rope
//! fields the slider wrote (or that a hand-written row carried as raw arguments) leave the row,
//! and what is left is the row of a model that was never stretched. Like a lift it changes the
//! spelling of the row and nothing else the engine would see apart from the field itself, writes
//! nothing, and is shown first (`ProfilePreview::lift_required` lists the occurrences that left).
//!
//! A field the engine does not declare, and a field the row states with a catalog key of its own
//! (the memory, `context_per_slot`), cannot leave: it has to be set. A field the row does not state
//! is a no-op, and the result then carries no write. Start at [`unset`].

use super::{LiftResult, Lifting, declared_by};
use crate::backend_kind::engine::EngineSpec;
use crate::backend_kind::knobs::KnobDecl;
use crate::config::Profile;
use crate::config::schema_v2::{Placement, Reasoning, Rope, Sampling, Speculative, Vision};
use crate::launch::knobs::RowKeys;
use crate::launch::resolve::{CELLS, Cell};

/// Takes the profile field `name` (as the catalog names it: `rope.scale`) out of the row whose
/// arguments are `row_args` and whose typed profile is `profile`, which holds the result. `None`
/// when the engine declares no such field or the row states it through a catalog key.
pub(crate) fn unset(
    spec: &EngineSpec,
    row_args: &[String],
    profile: &mut Profile,
    name: &str,
) -> Option<LiftResult> {
    let cells: Vec<&'static Cell> = CELLS
        .iter()
        .filter(|cell| cell.name == name && declared_by(spec, cell))
        .collect();
    let decls: Vec<&'static KnobDecl> = cells
        .iter()
        .filter_map(|cell| {
            spec.knobs
                .iter()
                .find(|decl| (decl.knob, decl.field) == (cell.knob, cell.field))
        })
        .collect();
    if cells.is_empty() || decls.iter().any(|decl| decl.row_key.is_some()) {
        return None;
    }
    let keys = RowKeys::default();
    let mut lifting = Lifting::new(spec, row_args, &keys, profile);
    for (cell, decl) in cells.iter().zip(&decls) {
        let spans = lifting.spans(decl);
        lifting.take(&spans);
        if !cell.state(spec, &lifting.next).is_empty() {
            (cell.clear)(&mut lifting.next);
            lifting.wrote(cell, Vec::new());
        }
    }
    prune(&mut lifting.next);
    Some(lifting.finish(profile))
}

/// Drops a part of the profile that holds nothing: clearing the last field of `[models.profile.rope]`
/// leaves a table of no key, which the catalog reads as no table at all.
fn prune(profile: &mut Profile) {
    fn empty<T: Default + PartialEq>(part: &mut Option<T>) {
        if part.as_ref().is_some_and(|inner| *inner == T::default()) {
            *part = None;
        }
    }
    empty::<Placement>(&mut profile.placement);
    empty::<Speculative>(&mut profile.speculative);
    empty::<Reasoning>(&mut profile.reasoning);
    empty::<Sampling>(&mut profile.sampling);
    empty::<Vision>(&mut profile.vision);
    empty::<Rope>(&mut profile.rope);
}
