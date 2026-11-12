//! The memory bandwidth of a graphics card, GB/s, by the name the inventory reports: the table of
//! `pairs/gpus.toml`, embedded as text like the shipped candidates (`shipped`), for the pair speed
//! estimate (`speed`). Start at `bandwidth_gbps`.
//!
//! **The rule of the match**, case-insensitively: the longest `pattern` that is a substring of the
//! card name wins, so `RTX 4060 Ti` answers for a 4060 Ti (288) and the shorter `RTX 4060` for the
//! card beside it (272). A card name that contains `laptop` matches only patterns that contain
//! `laptop`, and a pattern with `laptop` never matches a desktop name: a 4090 Laptop GPU is not the
//! desktop 4090, whose memory is twice as fast.
//!
//! **A name the table does not carry is `None`**, and the caller keeps the class by memory size
//! (`class_gbps`), whose figures are the ones the estimate assumed before it knew any names. The
//! table is the makers' published specification, not a measurement of this product: a measured
//! figure of a rig of this class replaces the whole estimate (`speed_of`), never one row of it. A
//! file that does not parse is an empty table, which leaves every card to its class: a defect of
//! the build, which `gpus_tests` finds by reading the table first.
//!
//! **The graphics of a processor** (`HardwareInventory::processor_graphics`) are the exception to
//! the class: their size is the BIOS share of system memory, not a card's, so a name the table does
//! not carry falls back to the system memory's bandwidth. The table holds the two Strix Halo
//! names, whose soldered memory is the same on every PC.

use serde::Deserialize;
use std::sync::OnceLock;

/// The card bandwidth table, as the build ships it.
const GPUS: &str = include_str!("../../../pairs/gpus.toml");
/// The one version of this format this build reads.
const SCHEMA: u32 = 1;
/// The word a mobile card's name and a mobile row's pattern both carry.
const LAPTOP: &str = "laptop";
/// MiB in a GiB, for the memory-size classes.
const GIB: u64 = 1_024;

/// The bandwidth of a card of up to 8 GiB, GB/s. Assumed until a measurement replaces it.
const CLASS_GBPS_UP_TO_8: u32 = 300;
/// The same, up to 12 GiB. Assumed until a measurement replaces it.
const CLASS_GBPS_UP_TO_12: u32 = 400;
/// The same, up to 16 GiB. Assumed until a measurement replaces it.
const CLASS_GBPS_UP_TO_16: u32 = 450;
/// The same, up to 24 GiB. Assumed until a measurement replaces it.
const CLASS_GBPS_UP_TO_24: u32 = 900;
/// The same, for a larger card. Assumed until a measurement replaces it.
const CLASS_GBPS_LARGER: u32 = 1_000;

/// One row of the table: the bandwidth of every card whose name contains `pattern`.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Gpu {
    /// The part of a card name this row answers for, lower-case (the match ignores case).
    pub(crate) pattern: String,
    /// The memory bandwidth the maker publishes, GB/s.
    pub(crate) bandwidth_gbps: u32,
}

/// The table file: its schema and its rows.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
struct GpusFile {
    /// The version of this format: 1.
    schema: u32,
    gpu: Vec<Gpu>,
}

impl Gpu {
    /// The row with its pattern in lower case, as the match reads it: the file writes a name the
    /// way the maker does, with capitals.
    fn lowered(self) -> Self {
        Self {
            pattern: self.pattern.to_ascii_lowercase(),
            bandwidth_gbps: self.bandwidth_gbps,
        }
    }
}

/// The rows of the shipped table, parsed once, each with its pattern in lower case. A file that
/// does not parse, or speaks another schema, is an empty table: every card is then left to its
/// memory-size class.
pub(crate) fn table() -> &'static [Gpu] {
    static ROWS: OnceLock<Vec<Gpu>> = OnceLock::new();
    ROWS.get_or_init(|| {
        toml::from_str::<GpusFile>(GPUS)
            .ok()
            .filter(|file| file.schema == SCHEMA)
            .map(|file| file.gpu.into_iter().map(Gpu::lowered).collect())
            .unwrap_or_default()
    })
}

/// The published memory bandwidth of the card `name`, GB/s: the longest pattern of the table that
/// is part of the name, among the rows of the kind of card the name is (see the module header).
/// `None` for a card the table does not carry, whose caller falls back to [`class_gbps`].
pub(crate) fn bandwidth_gbps(name: &str) -> Option<u32> {
    let name = name.to_ascii_lowercase();
    rows_of(&name, name.contains(LAPTOP))
        .max_by_key(|row| row.pattern.len())
        .map(|row| row.bandwidth_gbps)
}

/// The rows that speak of the lower-case `name`: a pattern that is part of it, and of the same
/// kind of card as the name — a `laptop` name matches only a `laptop` pattern, a desktop name
/// never one.
fn rows_of(name: &str, mobile: bool) -> impl Iterator<Item = &Gpu> {
    table().iter().filter(move |row| {
        name.contains(row.pattern.as_str()) && row.pattern.contains(LAPTOP) == mobile
    })
}

/// The bandwidth of the memory-size class a card of `card_mib` belongs to, GB/s: the figure the
/// estimate assumed for a card whose name it did not know, and the fallback for a card the table
/// does not carry. Assumed until a measurement of a PC of this class replaces it.
pub(crate) fn class_gbps(card_mib: u64) -> u32 {
    if card_mib <= 8 * GIB {
        CLASS_GBPS_UP_TO_8
    } else if card_mib <= 12 * GIB {
        CLASS_GBPS_UP_TO_12
    } else if card_mib <= 16 * GIB {
        CLASS_GBPS_UP_TO_16
    } else if card_mib <= 24 * GIB {
        CLASS_GBPS_UP_TO_24
    } else {
        CLASS_GBPS_LARGER
    }
}

/// The bandwidth of the graphics built into a processor whose name the table does not carry, GB/s:
/// that of the system memory they share (`speed::SYSTEM_BANDWIDTH_GBPS`), whatever share of it the
/// BIOS assigned them. Assumed until a measurement replaces it.
const PROCESSOR_GRAPHICS_GBPS: u32 = 60;

/// The bandwidth of a card of `card_mib` named `name`, GB/s: the table's figure for the name where
/// it carries one, the class of the memory size elsewhere. The graphics of a processor
/// (`processor_graphics`) never take the class of their size, which describes a card with its own
/// memory: their fallback is the system memory's. What the pair speed estimate reads.
pub(crate) fn card_gbps(name: Option<&str>, card_mib: u64, processor_graphics: bool) -> u32 {
    let named = name.and_then(bandwidth_gbps);
    if processor_graphics {
        return named.unwrap_or(PROCESSOR_GRAPHICS_GBPS);
    }
    named.unwrap_or_else(|| class_gbps(card_mib))
}
