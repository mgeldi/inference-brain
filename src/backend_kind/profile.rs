//! What an engine declares for the choice of an engine on a machine: the graphics cards it can use,
//! whether it needs one, what kind of work it is built to be fast at, and which models it reads.
//! One `const` per kind (`<KIND>_PROFILE`), gathered into the kind's capability table
//! (`BackendCapabilities::profile`), so the first-run recommendation
//! (`product::engine_recommendation`) asks the kind instead of branching on it (style rule 12).
//!
//! The figures are **declarations**, not measurements: each is what the kind's adapter, its install
//! recipe or its support row already says (`product::recipes::support_matrix`), put in one place.
//! A declared strength orders engines only where nobody has measured them against each other; a
//! measurement of the same model on comparable hardware always wins over it.
//!
//! A leaf of the catalog and of the launch types, like the rest of `backend_kind`.

use serde::{Deserialize, Serialize};

/// The maker of a graphics card. The words are the serde names the front end reads.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GpuVendor {
    Nvidia,
    Amd,
    Intel,
    Apple,
}

impl GpuVendor {
    /// The word on the wire and in a log.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Nvidia => "nvidia",
            Self::Amd => "amd",
            Self::Intel => "intel",
            Self::Apple => "apple",
        }
    }
}

/// Whether an engine runs without a usable graphics card.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GpuNeed {
    /// It runs on the processor alone; a card it can use only makes it faster.
    Optional,
    /// It has nothing to run on without a card it can use.
    Required,
}

/// The kind of work an engine is built to be fast at: what its maintainers declare, ordered by the
/// first-run recommendation only where no measurement decides.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ThroughputFocus {
    /// It reads almost every model and makes no claim to be faster at one kind.
    General,
    /// Large mixture-of-experts models whose experts stay in system memory while the card holds
    /// the rest, so the model is not limited by the card's memory.
    MoeOffload,
    /// One card, with the engine's own model format.
    SingleCard,
    /// Many requests at the same time; a single person's chat gains nothing from it.
    ManyRequests,
    /// Small and frugal rather than fast.
    Frugal,
}

/// Which models an engine reads, as far as the first model of the setup is concerned: the setup
/// offers GGUF files.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ModelFormat {
    /// A GGUF file as it comes from the hub.
    Gguf,
    /// A GGUF file plus files prepared for the engine (a pack, a draft, a tokenizer, an expert
    /// profile): the engine cannot start from the file alone.
    GgufPrepared,
    /// The engine's own format or a model folder, not the GGUF file the setup offers.
    Own,
}

/// What one kind declares for the choice of an engine. See the module header.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EngineProfile {
    /// Whether it runs without a card it can use.
    pub gpu: GpuNeed,
    /// The makers whose cards it can use; empty means a card of any maker.
    pub vendors: &'static [GpuVendor],
    /// What it is built to be fast at.
    pub focus: ThroughputFocus,
    /// Which models it reads.
    pub models: ModelFormat,
}

/// llama.cpp reads almost every model on the processor alone and uses any card: the install recipe
/// offers a Vulkan build next to the CPU one, and the adapter takes `-ngl` / `--fit` for the rest.
pub(super) const LLAMA_CPP_PROFILE: EngineProfile = EngineProfile {
    gpu: GpuNeed::Optional,
    vendors: &[],
    focus: ThroughputFocus::General,
    models: ModelFormat::Gguf,
};

/// vLLM needs a compatible NVIDIA CUDA runtime (the support row's requirement) and serves a model
/// folder or a hub reference, not a GGUF file.
pub(super) const VLLM_PROFILE: EngineProfile = EngineProfile {
    gpu: GpuNeed::Required,
    vendors: &[GpuVendor::Nvidia],
    focus: ThroughputFocus::ManyRequests,
    models: ModelFormat::Own,
};

/// NInfer's official build targets selected NVIDIA combinations (the support row) and serves its
/// own `.ninfer` artifact, with the weights in device memory.
pub(super) const NINFER_PROFILE: EngineProfile = EngineProfile {
    gpu: GpuNeed::Required,
    vendors: &[GpuVendor::Nvidia],
    focus: ThroughputFocus::SingleCard,
    models: ModelFormat::Own,
};

/// FreeToken runs without a card, and its acceleration is NVIDIA's (the support row). It reads an
/// model folder or a supported GGUF file.
pub(super) const FREETOKEN_PROFILE: EngineProfile = EngineProfile {
    gpu: GpuNeed::Optional,
    vendors: &[GpuVendor::Nvidia],
    focus: ThroughputFocus::Frugal,
    models: ModelFormat::Gguf,
};

/// Strata keeps its weights in system memory and streams the experts a token needs (the capability
/// table says `weights_in_vram: false`); the adapter reserves device memory with
/// `--vram-reserve-mib` and leaves the engine's SM120 kernel switches (an NVIDIA architecture) to
/// the engine. It starts from a pack and an MTP directory, not from the GGUF file alone.
pub(super) const STRATA_PROFILE: EngineProfile = EngineProfile {
    gpu: GpuNeed::Required,
    vendors: &[GpuVendor::Nvidia],
    focus: ThroughputFocus::MoeOffload,
    models: ModelFormat::GgufPrepared,
};

/// The row argument that names Strata's pack: the adapter refuses a launch without it
/// (`backends::strata`), so a row of Strata is only registered with it ([`BackendKind::prepared_row_flag`]).
pub const STRATA_PACK_FLAG: &str = "--pack";

impl crate::backend_kind::BackendKind {
    /// The argument a row of this kind must carry because its engine starts only from files prepared
    /// from the model (Strata's pack): a row registered without it would be refused at every start.
    /// `None` for a kind that starts from the model's own files, or gets what it needs itself
    /// (PolyStrata's tokenizer folder is made at registration).
    pub fn prepared_row_flag(self) -> Option<&'static str> {
        match self {
            Self::Strata => Some(STRATA_PACK_FLAG),
            _ => None,
        }
    }

    /// The one compute capability (major, minor) of NVIDIA card this kind's engine runs on, `None`
    /// for a kind that takes any card of its makers. Basalt's engine is built for Blackwell alone
    /// (12.0) and stops its start on any other card.
    pub fn card_architecture(self) -> Option<(u8, u8)> {
        match self {
            Self::Basalt => Some(super::basalt::COMPUTE_CAP),
            _ => None,
        }
    }
}

/// PolyStrata's `strata-poly` engine runs single-file mixture-of-experts models behind Strata's
/// server, on the same NVIDIA cards. The support row asks for a prepared checkout and the model
/// comes with its tokenizer, so a GGUF file alone does not start it.
pub(super) const POLYSTRATA_PROFILE: EngineProfile = EngineProfile {
    gpu: GpuNeed::Required,
    vendors: &[GpuVendor::Nvidia],
    focus: ThroughputFocus::MoeOffload,
    models: ModelFormat::GgufPrepared,
};

#[cfg(test)]
mod tests {
    use super::*;
    use crate::backend_kind::BackendKind;

    #[test]
    fn every_kind_declares_a_profile_and_a_required_card_names_its_makers() {
        for kind in BackendKind::ALL {
            let profile = kind.capabilities().profile;
            if profile.gpu == GpuNeed::Required {
                assert!(
                    !profile.vendors.is_empty(),
                    "{} needs a card but names no maker",
                    kind.as_str()
                );
            }
        }
    }

    #[test]
    fn the_general_engine_uses_any_card_and_reads_gguf() {
        let profile = BackendKind::LlamaCpp.capabilities().profile;
        assert!(profile.vendors.is_empty());
        assert_eq!(profile.gpu, GpuNeed::Optional);
        assert_eq!(profile.models, ModelFormat::Gguf);
    }

    #[test]
    fn the_words_of_a_vendor_are_its_serde_names() {
        for vendor in [
            GpuVendor::Nvidia,
            GpuVendor::Amd,
            GpuVendor::Intel,
            GpuVendor::Apple,
        ] {
            let json = serde_json::to_string(&vendor).expect("a vendor serialises");
            assert_eq!(json, format!("\"{}\"", vendor.as_str()));
        }
    }
}
