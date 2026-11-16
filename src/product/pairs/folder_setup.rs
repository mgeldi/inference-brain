//! The setup entry that sets up the model folder of a Hugging Face repository, and whether this PC
//! runs it. The Hugging Face tab lists a repository that is one released model folder (Edge0's) and
//! downloads it whole; where a shipped candidate is that folder's one-button setup, the tab names it
//! and says what its own figures say of this PC.
//!
//! Start at [`folder_fit`]. Two answers, never mixed up (`FolderBasis`):
//!
//! - **measured**: the repository is a shipped candidate's, and the verdict is the judge's own
//!   placement of the candidate on the PC's pools (`judge::place`), the rule the recommendation uses
//!   to offer the pair, so the tab and the recommendation agree;
//! - **estimated**: any other folder. Its files' sizes from the listing are read as the launch the
//!   adapter gives every row that states no option (`launcher::fit::folder::steady_reading`: the
//!   `du=q8` projection, the table read from the disk, the experts in the resident arena, the
//!   adapter's reserve, the engine's default context) and judged by the Pack rule on the PC's static
//!   pools (`pack::verdict`), the rule of the daemon's memory check at the start, **and** by the
//!   shipped folder entry's measured floor moved by the size of the experts. The Pack rule leaves
//!   out the engine's own process (45,470 MiB resident for 38,220 MiB of arena, measured), which
//!   the floor includes, so a folder with the shipped entry's files is never told "fits" on a PC
//!   that entry's floor refuses. The daemon's own start check shares that gap. It is worked out,
//!   not measured. The KV figure is the 145B's per-token cost; for a 120B folder it is approximate.
//!
//! It reads nothing but the hardware and the sizes it is given: no hub, no file, no process.

use super::candidate::CandidateFloor;
use super::folder_offer::FOLDER_CONTEXT;
use super::judge::{Pools, meets, memory_of, place};
use super::offer::Offer;
use super::shipped;
use crate::backend_kind::BackendKind;
use crate::backend_kind::fit_rules::FitRule;
use crate::backends::edge0::EDGE0_RESERVE_MIB;
use crate::launcher::fit::{folder, pack};
use crate::product::HardwareInventory;
use crate::product::engine_recommendation::Machine;
use crate::protocol::models::FitVerdict;
use serde::Serialize;

const MIB: u64 = 1_048_576;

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

/// What a verdict on a folder stands on.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum FolderBasis {
    /// A shipped candidate's own placement, which was measured on a PC of this class.
    Measured,
    /// The rule of the memory check at the start, worked out from the listing's file sizes.
    Estimated,
}

/// Whether this PC runs a folder, and what the answer stands on.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct FolderFit {
    /// `Some(true)` the PC places the folder, `Some(false)` it does not; `None` when the PC states
    /// no card memory or no system memory, or the listing lacks a file the rule weighs.
    pub(crate) runs: Option<bool>,
    pub(crate) basis: FolderBasis,
}

impl FolderFit {
    /// A folder nobody has judged: no answer, as an estimate.
    pub(crate) const UNKNOWN: Self = Self {
        runs: None,
        basis: FolderBasis::Estimated,
    };
}

/// The shipped candidate whose model folder is `repo` (compared without regard to case, as the hub
/// does).
pub(crate) fn shipped_folder(repo: &str) -> Option<&'static Offer> {
    shipped::candidates()
        .iter()
        .find(|offer| offer.is_folder() && offer.repo.eq_ignore_ascii_case(repo))
}

/// The shipped candidate whose model folder is `repo`, and whether `hardware` runs it.
pub(crate) fn folder_setup(repo: &str, hardware: &HardwareInventory) -> Option<FolderSetup> {
    let offer = shipped_folder(repo)?;
    let pools = Pools::of(&Machine::of(hardware));
    Some(FolderSetup {
        pair: offer.id.clone(),
        label: offer.label.clone(),
        runs: measured_runs(offer, &pools),
    })
}

/// Whether `hardware` runs the folder of `repo`: a shipped candidate's own placement where there is
/// one, else the estimate from `size_of` (the size of a file of the folder, by its path).
pub(crate) fn folder_fit(
    repo: &str,
    hardware: &HardwareInventory,
    size_of: impl Fn(&str) -> Option<u64>,
) -> FolderFit {
    let pools = Pools::of(&Machine::of(hardware));
    match shipped_folder(repo) {
        Some(offer) => FolderFit {
            runs: measured_runs(offer, &pools),
            basis: FolderBasis::Measured,
        },
        None => FolderFit {
            runs: estimated_runs(&pools, size_of),
            basis: FolderBasis::Estimated,
        },
    }
}

/// The candidate's placement on `pools`; `None` when the PC states no card or no system memory.
fn measured_runs(offer: &Offer, pools: &Pools) -> Option<bool> {
    (pools.card_mib.is_some() && pools.ram_mib.is_some()).then(|| place(offer, pools).is_some())
}

/// The Pack rule's verdict on the folder whose files weigh what `size_of` says, as the adapter
/// launches it by default, on the PC's static pools, and whether the PC reaches the shipped entry's
/// floor moved to this folder's experts ([`reaches_measured_floor`]).
fn estimated_runs(pools: &Pools, size_of: impl Fn(&str) -> Option<u64>) -> Option<bool> {
    let (card, ram) = (pools.card_mib?, pools.ram_mib?);
    let FitRule::Folder(rule) = BackendKind::Edge0.capabilities().fit else {
        return None;
    };
    let reading = folder::steady_reading(rule, EDGE0_RESERVE_MIB, size_of)?;
    let figures = folder::figures_of(rule, reading, u64::from(FOLDER_CONTEXT));
    match pack::verdict(figures, &memory_of(card, Some(ram))) {
        FitVerdict::Gpu | FitVerdict::SystemMemory => {
            Some(reaches_measured_floor(figures.expert_mib?, card, ram))
        }
        FitVerdict::DoesNotFit => Some(false),
        FitVerdict::Unknown => None,
    }
}

/// Whether a PC of `card` and `ram` MiB reaches the shipped folder entry's floor, moved by how much
/// more (or less) expert weight this folder has than the entry's. The floor is measured on the
/// engine's whole process: the arena of the experts, the engine's own memory beside it and the
/// 4 GiB of headroom the launch keeps, all of which the Pack rule's static test leaves out. With no
/// shipped folder entry to anchor on the Pack verdict stands alone.
fn reaches_measured_floor(expert_mib: u64, card: u64, ram: u64) -> bool {
    let Some((floor, measured_mib)) = measured_floor() else {
        return true;
    };
    let moved = |mib: u64| mib.saturating_add(expert_mib).saturating_sub(measured_mib);
    let floor = CandidateFloor {
        ram_mib: moved(floor.ram_mib),
        memory_mib: moved(floor.memory_mib),
    };
    meets(floor, card, ram)
}

/// The floor of the shipped folder entry and the MiB of experts (its expert file) it was measured
/// with.
fn measured_floor() -> Option<(CandidateFloor, u64)> {
    shipped::candidates()
        .iter()
        .filter(|offer| offer.is_folder())
        .find_map(|offer| Some((offer.floor?, offer.size_bytes? / MIB)))
}
