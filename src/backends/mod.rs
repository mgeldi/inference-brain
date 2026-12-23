//! The backend adapters: one module per server the supervisor can launch (`llama_cpp`, `vllm`,
//! `ninfer`, `freetoken`, `strata`, `polystrata`, `edge0`). Each turns a catalog row, a preset and a launch
//! request into a `LaunchCommand`, and holds only what is particular to its server. The steps they
//! share are in `common`; `strata_ple` finds the shard of a split Strata model that holds its
//! per-layer token-embedding table, and `strata_mtp` keeps a Strata row's draft layers on the line
//! only while their folder is complete.
//!
//! Start at `crate::launcher::build_command`, which picks the adapter of the model's
//! `BackendKind` from the registry in `adapter`, then at the `build_command` of that backend.
//! What a kind can do (slots path, prompt cache, readiness, shutdown) is data in
//! `BackendKind::capabilities()` and, with the rest of its record, `BackendKind::spec()`; an
//! adapter does not branch on another backend, and a call site asks the capabilities, not the
//! kind.
//!
//! Building a command is pure. It reads the catalog, the request and at most the GGUF headers of a
//! model's shards, and creates no directory and starts no process; the preparation a launch needs (cache directory, request log) happens at
//! spawn.

pub(crate) mod adapter;
pub(crate) mod basalt;
pub(crate) mod builds;
pub(crate) mod common;
pub(crate) mod edge0;
pub(crate) mod freetoken;
pub(crate) mod llama_cpp;
pub(crate) mod llama_retired;
mod llama_template;
pub(crate) mod managed;
pub(crate) mod ninfer;
pub(crate) mod polystrata;
pub(crate) mod program;
pub(crate) mod python_environment;
pub(crate) mod strata;
pub(crate) mod strata_component;
pub(crate) mod strata_glimmer;
pub(crate) mod strata_inkling;
pub(crate) mod strata_mtp;
pub(crate) mod strata_own;
pub(crate) mod strata_ple;
pub(crate) mod strata_qwen4;
pub(crate) mod strata_setup;
mod strata_vision;
pub(crate) mod vllm;
pub(crate) mod vllm_tools;

#[cfg(test)]
pub(crate) mod tests;

use crate::backend_kind::BackendKind;

/// The slots endpoint of the backend that runs, `None` for a backend that has none and for no
/// backend at all: a model that is not running has no endpoint, and no engine stands in for it.
pub(crate) fn current_slots_path(backend: Option<BackendKind>) -> Option<&'static str> {
    backend?.capabilities().slots_path
}
