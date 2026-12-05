//! The facts Inference Brain reads out of a model file, and the bounded reader that gets them.
//!
//! One submodule per file format: `gguf` is the GGUF metadata reader, and `gguf_weights` is the
//! cost of what that reader walks — the bytes of a model's tensors, split into the dense part, the
//! routed experts and the per-layer token-embedding table; `gguf_layers` is the same walk kept
//! layer by layer, which is what prices a placement option of a launch that offloads;
//! `directory_weights` is the weight files
//! of a serving directory and `hf_config` the cache dimensions its `config.json` states; `quant` names the quantisation a GGUF's file type states; `parameters`
//! works out the total parameters a header states, for a `/models` row;
//! `chat_template` answers, from a path, whether a file's chat template asks the model to think or
//! names an image part;
//! `soundness` says whether a file named like a GGUF is one, whole (empty, another kind of file,
//! an unreadable table, tensor data beyond the end of the file).
//! The reader is
//! shared by `context_probe` (the context estimate), `launch` (the rules that need a fact of the
//! file: R-02 and R-10), the fit of a `/models` row and the registration of a model file, which
//! is why it is a module of its own and not part of the probe.
//!
//! A leaf of the layer graph (L0): it names no other module of the crate.

pub(crate) mod basalt;
pub(crate) mod chat_template;
pub(crate) mod directory_weights;
pub(crate) mod gguf;
pub(crate) mod gguf_layers;
pub(crate) mod gguf_weights;
pub(crate) mod hf_config;
pub(crate) mod ninfer;
pub(crate) mod parameters;
pub(crate) mod quant;
pub(crate) mod soundness;
pub(crate) mod strata_qwen4;

#[cfg(test)]
mod gguf_base_model_tests;
#[cfg(test)]
mod gguf_cache_tests;
#[cfg(test)]
mod gguf_hybrid_tests;
#[cfg(test)]
mod gguf_template_tests;
#[cfg(test)]
mod gguf_tests;
#[cfg(test)]
mod gguf_vision_tests;
#[cfg(test)]
mod parameters_tests;
#[cfg(test)]
mod soundness_tests;
