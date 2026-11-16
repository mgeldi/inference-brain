//! The setup entry that sets up the model folder of a Hugging Face repository, and whether this PC
//! runs it. The Hugging Face tab lists a repository that is one released model folder (Edge0's)
//! without a file to pick; where a shipped candidate is that folder's one-button setup, the tab names
//! it and says what its own figures say of this PC.
//!
//! Start at [`folder_setup`]. The verdict is the judge's own placement of the candidate on the PC's
//! pools (`judge::place`), the rule the recommendation uses to offer the pair, so the tab and the
//! recommendation agree. It reads nothing but the hardware it is given: no hub, no file, no process.

use super::judge::{Pools, place};
use super::shipped;
use crate::product::HardwareInventory;
use crate::product::engine_recommendation::Machine;
use serde::Serialize;

/// The shipped candidate that sets up one repository's model folder.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct FolderSetup {
    /// The candidate's id (`edge0-145b-q3k`).
    pub(crate) pair: String,
    /// The label the setup shows it under (`Edge0 145B Q3_K`).
    pub(crate) label: String,
    /// Whether the candidate's own figures place it on this PC; `None` when the PC states no card
    /// memory or no system memory, which a placement cannot be judged without.
    pub(crate) runs: Option<bool>,
}

/// The shipped candidate whose model folder is `repo` (compared without regard to case, as the hub
/// does), and whether `hardware` runs it.
pub(crate) fn folder_setup(repo: &str, hardware: &HardwareInventory) -> Option<FolderSetup> {
    let offer = shipped::candidates()
        .iter()
        .find(|offer| offer.is_folder() && offer.repo.eq_ignore_ascii_case(repo))?;
    let pools = Pools::of(&Machine::of(hardware));
    let judged = pools.card_mib.is_some() && pools.ram_mib.is_some();
    Some(FolderSetup {
        pair: offer.id.clone(),
        label: offer.label.clone(),
        runs: judged.then(|| place(offer, &pools).is_some()),
    })
}
