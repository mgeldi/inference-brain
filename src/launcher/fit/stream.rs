//! The Stream rule: a FreeToken launch, which stands on the card its `--gpu` names unless the
//! row says otherwise (T-09G3).
//!
//! FreeToken is a CUDA engine. Its `--gpu` is a device **index**: the adapter writes it from the
//! host settings whenever the overlay names a GPU, to *every* launch, so it says which card and
//! nothing about where the weights stand. Where they stand is the row's placement knobs, and the
//! engine's own knob table (0.1.3) declares an offloading mixture-of-experts engine:
//!
//! - `--moe-strategy auto|fused|offload|cpu|hybrid`, `--moe-cache-size` ("expert slots in GPU
//!   memory"), `--memory-ratio` and `--ple-backend pinned|disk`.
//!
//! No source in this repository says what share of the model each of them leaves on the card, so
//! a row that states **any** of them is placed by a rule nobody has sourced and is `unknown`;
//! a row that states none, with `--gpu`, is a resident launch: the weights of the directory on
//! the card, the resident rule, the preflight's block rule on the weights first. There is no CPU
//! row: `--device` is in no knob table, no adapter and no document of this repository, and a row
//! that carries it is `unknown` too. A row that states no `--gpu` is placed nowhere the daemon
//! can see.
//!
//! A directory artifact states no cache dimensions (`KvShape::CALIBRATION` is one measured
//! model's, 16 KiB a token at f16), so the cache of a FreeToken row is a guess and the rule does
//! not state it: the split carries `kv_mib: null`, the resident rule's block rule on the weights
//! still speaks, and the rest is `unknown`.

use super::super::preflight::LaunchFacts;
use crate::backend_kind::fit_rules::{StreamFigures, StreamRule};
use crate::launch::kv_shape::Basis;
use crate::protocol::models::FitSplitDto;

/// The Stream rule's figures for one launch, `None` when the row is placed by no rule: it states
/// no `--gpu`, or it states a knob that moves weights, or an option nobody documents. The weights
/// arrive floored — `fit::launch_figures` applies the preflight's 1 MiB floor once, for every
/// rule — so a stub artifact states no weight to place.
pub(crate) fn figures(_rule: StreamRule, facts: &LaunchFacts) -> Option<StreamFigures> {
    facts.flags.on_the_card.then_some(StreamFigures {
        kv_sized: facts.shape.basis != Basis::Calibration,
    })
}

/// The resident split of a launch on the card, without the cache the model file did not size.
pub(crate) fn split(figures: StreamFigures, resident: Option<FitSplitDto>) -> Option<FitSplitDto> {
    resident.map(|split| FitSplitDto {
        kv_mib: split.kv_mib.filter(|_| figures.kv_sized),
        ..split
    })
}
