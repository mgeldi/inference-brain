//! The one-button setup of a recommended pair, as the library knows it: what the chain asks of the
//! process it runs in (`SetupDoor`), what a request is checked against (`validate`), and why a
//! request or a part stops (`SetupError`). The chain itself is `chain::run`.
//!
//! The chain is a composition of the product's own actions: it installs the engine, downloads the
//! model and starts it through the doors the window's actions pass, and writes no file of its own.
//! It needs a process that can run those actions (the desktop core, `desktop::pair_setup`), so
//! this module knows it only through the trait below, and the tests drive it with a scripted door.
//!
//! The request is what the window showed: the candidate's id, the memory (context) and the place.
//! The candidate is found again from the shipped and the machine's own lists, and the request is
//! refused for an id that is not on them, a pair that is set up by hand, a memory outside what the
//! candidate offers, and experts in system memory for a model that has none. The fit is not judged
//! again: the daemon's own memory check at the start is the gate that counts.

use super::offer::Offer;
use super::progress::PairSetupRequest;
use super::rank::route_for;
use super::types::{PlacementKind, SetupRoute};
use super::world::EngineFact;
use crate::backend_kind::ModelFormat;
use crate::product::types::{JobId, JobSnapshot, ModelDraft, ProductAction, ProductSnapshot};

/// What the chain asks of the process it runs in. The desktop core implements it over
/// `DesktopCore::dispatch`, so that each part passes the doors a window's action passes.
pub(crate) trait SetupDoor: Send + Sync {
    /// Queues `action` as a job, through the doors of the process.
    fn queue(&self, action: ProductAction) -> Result<JobId, SetupError>;
    /// Registers a model file that is already in the models folder as a row that replaces none: the
    /// key is numbered inside the catalog write, against the effective catalog as it stands then
    /// (the shared file, the user catalog and the overlay). Answers the key the row was written
    /// under, which is the one to start.
    fn register(&self, draft: &ModelDraft) -> Result<String, SetupError>;
    /// The job `id` as it stands now, or `None` when the store has forgotten it.
    fn job(&self, id: &str) -> Option<JobSnapshot>;
    /// Asks the job `id` to stop; a job that has finished is left alone.
    fn cancel(&self, id: &str);
    /// The product as it stands now: the runtimes, the catalog, the state of the catalog, the paths.
    fn facts(&self) -> ProductSnapshot;
    /// The catalog key of the model the daemon serves or loads, if any.
    fn serving(&self) -> Option<String>;
    /// Whether the launch that serves loads draft layers of their own (`/status` `draft_layers`);
    /// `None` when nothing serves or the daemon does not say.
    fn serving_draft_layers(&self) -> Option<bool>;
    /// Waits between two looks at a sub-job (a quarter of a second in production).
    fn pause(&self);
}

/// Why a setup was refused or a part stopped. The words are what the window shows beside its own
/// sentence for the part.
#[derive(Debug, thiserror::Error)]
pub enum SetupError {
    #[error("`{id}` is not a model and engine pair on this PC's list")]
    UnknownPair { id: String },
    #[error("`{label}` is set up by hand; the one button cannot do it. {summary}")]
    SetUpByHand { label: String, summary: String },
    #[error(
        "the memory (context) of {asked} tokens is outside the {min} to {max} tokens that `{label}` offers"
    )]
    ContextOutOfRange {
        label: String,
        asked: u32,
        min: u32,
        max: u32,
    },
    #[error("`{label}` keeps no experts, so they cannot stay in system memory")]
    NoExperts { label: String },
    #[error("a setup is already running")]
    AlreadyRunning,
    /// A door of the process refused the part before it started.
    #[error("{words}")]
    Refused { words: String },
    /// A part ran and did not finish; the words are the job's own.
    #[error("{words}")]
    Failed { words: String },
}

/// A request that passed `validate`: the candidate and the choices the window made.
#[derive(Clone, Debug)]
pub(crate) struct Resolved {
    pub(super) offer: Offer,
    pub(super) context: u32,
    pub(super) placement: PlacementKind,
    /// What the hub says the file weighs, in bytes: a file in the models folder of another size is
    /// not this model.
    pub(super) size_bytes: u64,
    /// The SHA-256 the hub publishes for the file; the download is checked against it.
    pub(super) sha256: String,
}

impl Resolved {
    pub(crate) fn select_companions(&mut self, hardware: &crate::product::HardwareInventory) {
        let machine = crate::product::engine_recommendation::Machine::of(hardware);
        if let std::borrow::Cow::Owned(selected) =
            super::strata_ple::for_machine(&self.offer, &machine)
        {
            self.offer = selected;
        }
    }

    /// The candidate's label (`Qwen3 8B`).
    pub(crate) fn label(&self) -> &str {
        &self.offer.label
    }

    /// The engine's backend word (`llama-cpp`).
    pub(crate) fn engine(&self) -> &'static str {
        self.offer.backend.as_str()
    }
}

/// The request, checked against the candidate it names among `offers`.
pub(crate) fn validate(
    request: &PairSetupRequest,
    offers: &[Offer],
    engines: &[EngineFact],
) -> Result<Resolved, SetupError> {
    let offer = offers
        .iter()
        .find(|offer| offer.id == request.id)
        .ok_or_else(|| SetupError::UnknownPair {
            id: request.id.clone(),
        })?;
    let engine = engines.iter().find(|engine| engine.kind == offer.backend);
    let (true, Some(size_bytes), Some(sha256), SetupRoute::OneButton) = (
        offer.is_folder()
            || offer.is_own_pack()
            || matches!(
                offer.format(),
                ModelFormat::Gguf | ModelFormat::GgufPrepared
            ),
        offer.size_bytes,
        offer.sha256.clone(),
        route_for(engine, offer),
    ) else {
        return Err(SetupError::SetUpByHand {
            label: offer.label.clone(),
            summary: offer.summary.clone(),
        });
    };
    if request.context < offer.min_context || request.context > offer.context {
        return Err(SetupError::ContextOutOfRange {
            label: offer.label.clone(),
            asked: request.context,
            min: offer.min_context,
            max: offer.context,
        });
    }
    if request.placement == PlacementKind::ExpertsInMemory && offer.experts().is_none() {
        return Err(SetupError::NoExperts {
            label: offer.label.clone(),
        });
    }
    Ok(Resolved {
        offer: offer.clone(),
        context: request.context,
        placement: request.placement,
        size_bytes,
        sha256,
    })
}
