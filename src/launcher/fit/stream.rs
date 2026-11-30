//! The Stream rule: a FreeToken launch, which stands on the card its `--gpu` names (the first
//! card where it names none) unless the row says otherwise.
//!
//! FreeToken is a CUDA engine. Its `--gpu` is a device **index**: the adapter writes it from the
//! host settings whenever the overlay names a GPU, to *every* launch, so it says which card and
//! nothing about where the weights stand. Where they stand is the row's placement knobs, and the
//! engine's own knob table (0.2.3) declares an offloading mixture-of-experts engine:
//!
//! - `--moe-strategy auto|fused|offload|cpu|hybrid`, `--moe-cache-size` ("expert slots in GPU
//!   memory"), `--memory-ratio` and `--ple-backend pinned|disk`.
//!
//! No source in this repository says what share of the model each of them leaves on the card, so
//! a row that states **any** of them is placed by a rule nobody has sourced and is `unknown`;
//! a row that states none is a resident launch: the weights of the directory on the card, the
//! resident rule, the preflight's block rule on the weights first. A CUDA engine that names no
//! device runs on the first, so a row without `--gpu` is judged on the card as well. There is no
//! CPU row: `--device` is in no knob table, no adapter and no document of this repository, and a
//! row that carries it is `unknown`.
//!
//! A directory artifact states its cache dimensions in its `config.json` (`model_file::hf_config`);
//! where it states too little, the cache of a FreeToken row is the
//! estimate's calibration (`KvShape::CALIBRATION`, one measured model's 16 KiB a token at f16),
//! as the estimate of every engine is where the file says nothing: the row is judged on it.

use super::super::preflight::LaunchFacts;
use crate::backend_kind::fit_rules::StreamFigures;

/// The Stream rule's figures for one launch, `None` when the row is placed by no rule: it states
/// a knob that moves weights, or an option nobody documents (the knobs and options are the
/// rule's data, read into `facts.flags.on_the_card` by `fit::flags`). The weights arrive floored
/// — `fit::launch_figures` applies the preflight's 1 MiB floor once, for every rule — so a stub
/// artifact states no weight to place.
pub(crate) fn figures(facts: &LaunchFacts) -> Option<StreamFigures> {
    facts.flags.on_the_card.then_some(StreamFigures)
}
