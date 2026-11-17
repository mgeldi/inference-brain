//! What a launch is and the pure helpers over it: the request and command types, the option
//! lists in a command's arguments, shell quoting for display, the parameter projection shown to
//! users, the error a launch fails with, the plan that carries a launch from the command an
//! adapter rendered to the one that runs, the readings of an engine's knobs in a launch's
//! arguments, the typed profile of a row in an engine's arguments and back (`resolve`, `lift`),
//! the rules that are judged over a fact of the model file (`file_rules`), and what a launch that
//! has never run is expected to cost the card: the VRAM estimate (`estimate`), the cache types it
//! states (`kv_precision`), the dimensions of the model's cache (`kv_shape`) and the bytes the two
//! make (`kv_size`), the projector its card holds (`projector`), whether it reads images at all
//! (`vision`), the ceiling of the model it loads (`max_context`) and how far a model's memory may be
//! stretched by evidence (`context_reach`).
//! A leaf of the catalog, of the backend adapters and of the gateway's wire edit: it names
//! `backend_kind`, `model_file` and the catalog's error type, and `json_keys` names nothing at
//! all.

pub(crate) mod argv;
pub(crate) mod context_reach;
mod error;
pub(crate) mod estimate;
pub(crate) mod file_rules;
pub(crate) mod follow;
pub(crate) mod json_keys;
pub(crate) mod knobs;
pub(crate) mod kv_precision;
pub(crate) mod kv_shape;
pub(crate) mod kv_size;
pub(crate) mod lift;
pub(crate) mod max_context;
pub(crate) mod params;
pub(crate) mod plan;
pub(crate) mod projector;
pub(crate) mod quote;
mod reasoning_cells;
pub(crate) mod resolve;
pub(crate) mod slots;
mod types;
pub(crate) mod vision;

#[cfg(test)]
mod context_reach_evidence_tests;
#[cfg(test)]
mod context_reach_strata_original_tests;
#[cfg(test)]
mod context_reach_table_tests;
#[cfg(test)]
mod context_reach_tests;
#[cfg(test)]
mod file_rules_tests;
#[cfg(test)]
mod kv_hybrid_tests;
#[cfg(test)]
mod kv_swa_tests;
#[cfg(test)]
mod lift_codes_tests;
#[cfg(test)]
mod lift_fields_tests;
#[cfg(test)]
mod lift_tests;
#[cfg(test)]
mod lift_unset_tests;
#[cfg(test)]
mod reader_error_tests;
#[cfg(test)]
mod resolve_tests;
#[cfg(test)]
pub(crate) mod vision_spellings_tests;
#[cfg(test)]
mod vision_tests;

pub(crate) use error::{ArgSource, LaunchError, SERVER_INT_MAX};
pub(crate) use types::{LaunchCommand, LaunchRequest};
