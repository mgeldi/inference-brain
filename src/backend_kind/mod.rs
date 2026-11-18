//! The canonical backend identities (`BackendKind`) shared by the supervisor and the desktop
//! product services, and what each identity declares about itself: its capabilities
//! (`capabilities`), the artifact arguments it validates (`artifacts`), the record that gathers
//! them with its listen flags and launch hooks (`engine`), the rules that detect what an
//! installed build can do (`features`) and the knobs it exposes and the rules that tie them
//! together (`knobs`; the rows of llama.cpp, NInfer, Strata and PolyStrata are in
//! `llama_cpp_knobs`, `ninfer_knobs`, `strata_knobs` and `polystrata_knobs`) and what it declares
//! for the choice of an engine on a machine (`profile`) and how it turns images on (`vision`).
//! Edge0's record is `edge0`, a table of its own beside the others, and Basalt's is `basalt`.
//!
//! The fit of a row on the machine is a rule per engine, and the rules are data too:
//! `fit_rules` declares which flag of each engine states which placement, and the rule with one
//! launch's figures in it.
//!
//! `BackendKind` is public API. The values of the catalog's `backend_kind` field are its serde
//! names, which `as_str` and `FromStr` repeat; a new kind goes into `ALL`, `as_str` and its serde
//! name together. A call site that needs a difference between backends asks
//! `BackendKind::capabilities()` (or `BackendKind::spec()`), which declare one table per kind,
//! instead of branching on the kind.
//!
//! A leaf of the catalog and of the launch types: it names only `platform`.

pub(crate) mod artifacts;
pub(crate) mod basalt;
pub(crate) mod capabilities;
pub(crate) mod edge0;
pub(crate) mod engine;
pub(crate) mod features;
pub(crate) mod fit_rules;
pub(crate) mod kernel_jit;
pub(crate) mod knobs;
mod llama_cpp_knobs;
mod ninfer_knobs;
mod polystrata_knobs;
pub(crate) mod profile;
pub(crate) mod refusal;
mod sample;
pub(crate) mod strata_knobs;
pub(crate) mod telemetry;
pub(crate) mod vision;

#[cfg(test)]
mod capability_flags_tests;
#[cfg(test)]
mod fit_rules_tests;
#[cfg(test)]
mod refusal_tests;
#[cfg(test)]
mod slot_context_tests;
#[cfg(test)]
mod telemetry_tests;
#[cfg(test)]
mod vision_tests;

pub use profile::{
    EngineProfile, GpuNeed, GpuVendor, ModelFormat, STRATA_PACK_FLAG, ThroughputFocus,
};
pub use sample::SampleThinking;
use std::str::FromStr;

/// A backend name that no [`BackendKind`] has.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
#[error("unknown backend `{0}`")]
pub struct UnknownBackend(pub String);

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Deserialize, serde::Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum BackendKind {
    LlamaCpp,
    Vllm,
    #[serde(rename = "ninfer")]
    NInfer,
    #[serde(rename = "freetoken")]
    FreeToken,
    Strata,
    /// PolyStrata's `strata-poly` engine (single-file MoE models) behind Strata's HTTP server.
    #[serde(rename = "polystrata")]
    PolyStrata,
    /// Edge0's `edge0-infer serve`, which starts its `edge0-strata` engine (a Strata fork for the
    /// Edge0 145B and 120B latent-MoE models) and proxies its HTTP API.
    #[serde(rename = "edge0")]
    Edge0,
    /// Basalt's `basalt serve`, the Python server of a Blackwell-only fork of Strata, which starts
    /// the engine on its own port and reads one `.basalt` file in place.
    #[serde(rename = "basalt")]
    Basalt,
}

impl BackendKind {
    /// Every kind, in declaration order. A new variant goes here and into [`Self::as_str`].
    pub const ALL: [Self; 8] = [
        Self::LlamaCpp,
        Self::Vllm,
        Self::NInfer,
        Self::FreeToken,
        Self::Strata,
        Self::PolyStrata,
        Self::Edge0,
        Self::Basalt,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::LlamaCpp => "llama-cpp",
            Self::Vllm => "vllm",
            Self::NInfer => "ninfer",
            Self::FreeToken => "freetoken",
            Self::Strata => "strata",
            Self::PolyStrata => "polystrata",
            Self::Edge0 => "edge0",
            Self::Basalt => "basalt",
        }
    }

    pub fn default_runtime_id(self) -> &'static str {
        self.as_str()
    }
}

impl FromStr for BackendKind {
    type Err = UnknownBackend;

    /// The kind whose [`BackendKind::as_str`] is `name`.
    fn from_str(name: &str) -> Result<Self, Self::Err> {
        Self::ALL
            .into_iter()
            .find(|kind| kind.as_str() == name)
            .ok_or_else(|| UnknownBackend(name.to_owned()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Position in [`BackendKind::ALL`]. The match is exhaustive, so a new variant fails to
    /// compile here until it is also added to `ALL`.
    fn position(kind: BackendKind) -> usize {
        match kind {
            BackendKind::LlamaCpp => 0,
            BackendKind::Vllm => 1,
            BackendKind::NInfer => 2,
            BackendKind::FreeToken => 3,
            BackendKind::Strata => 4,
            BackendKind::PolyStrata => 5,
            BackendKind::Edge0 => 6,
            BackendKind::Basalt => 7,
        }
    }

    #[test]
    fn all_lists_every_kind_once_in_declaration_order() {
        for (index, kind) in BackendKind::ALL.into_iter().enumerate() {
            assert_eq!(position(kind), index);
        }
    }

    #[test]
    fn every_kind_parses_from_its_name() {
        for kind in BackendKind::ALL {
            assert_eq!(kind.as_str().parse::<BackendKind>(), Ok(kind));
        }
    }

    #[test]
    fn an_unknown_name_is_refused_with_the_name() {
        let error = "unknown-backend".parse::<BackendKind>().unwrap_err();
        assert_eq!(error, UnknownBackend("unknown-backend".to_owned()));
    }

    #[test]
    fn error_text_is_unchanged() {
        assert_eq!(
            UnknownBackend("x".to_owned()).to_string(),
            "unknown backend `x`"
        );
    }
}
