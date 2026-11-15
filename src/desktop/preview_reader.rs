//! The picture reader a window has staged but not applied, as the profile preview counts it.
//!
//! The switch of "Understand images" is a staged change like every other on the model page: the
//! person sees "Fits" or "Does not fit" with its ways out **before** the restart. The row the
//! preview edits does not carry the reader yet (`ProductAction::SetVision` writes it when applied),
//! so the window states it beside the edits: on, with the bytes of the file the switch would load
//! when it knows them, or off. [`counted`] is the one place that turns that into the projector the
//! estimate and the fit weigh (`launch::projector::ProjectorBytes`); with nothing staged it is the
//! projector the plan's own command loads, as before. The memory check at the restart stays the
//! gate either way. Start at [`counted`].

use serde::Deserialize;

use crate::launch::plan::LaunchPlan;
use crate::launch::projector::{ProjectorBytes, stands_on_card};
use crate::launcher::preflight::projector_bytes;

/// The staged switch: whether images are to be on, and the size of the reader file "on" loads.
#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq)]
pub struct StagedReader {
    pub on: bool,
    /// The reader's bytes when the window knows them (`VisionOffer.reader`); an "on" with no
    /// figure is a projector the estimate cannot weigh, which says nothing and counts no zero.
    #[serde(default)]
    pub bytes: Option<u64>,
}

impl StagedReader {
    /// What the card holds for the staged reader in the launch of `plan`: nothing for a reader the
    /// engine starts on demand.
    fn projector(self, plan: &LaunchPlan) -> ProjectorBytes {
        match (self.on, self.bytes) {
            (false, _) => ProjectorBytes::Absent,
            (true, _) if !stands_on_card(plan) => ProjectorBytes::Absent,
            (true, bytes) => ProjectorBytes::on_card(bytes),
        }
    }
}

/// The projector the preview counts for `plan`: the staged reader's, or the plan's own.
pub(crate) fn counted(staged: Option<StagedReader>, plan: &LaunchPlan) -> ProjectorBytes {
    staged.map_or_else(|| projector_bytes(plan), |staged| staged.projector(plan))
}
