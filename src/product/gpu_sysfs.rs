//! The AMD and Intel graphics cards of a Linux host, read from the kernel's `sysfs`.
//!
//! `nvidia-smi` is the source of NVIDIA's cards (`crate::gpu`), and it names no other maker, so a
//! PC with an AMD or Intel card was read as a PC with no card at all. This reads the DRM devices: a
//! `card<N>` entry whose `device` link leads to a PCI device of AMD (`0x1002`) or Intel (`0x8086`)
//! with a display class (`0x0300`, `0x0302`, `0x0380`) is a graphics card, and one per PCI address.
//! A device of any other maker is not read here, NVIDIA's least of all.
//!
//! **The graphics built into a processor are left out**, because the product judges a model on a
//! card it can give to a model: AMD's by the header of `gpu_metrics`, whose `format_revision` is 1
//! for a discrete card and 2 or 3 for an APU (a device with no readable `gpu_metrics` counts as
//! discrete), and Intel's by the fixed PCI address its integrated graphics sits at.
//!
//! A card's **name** is the row of the PCI id database (`/usr/share/hwdata/pci.ids`, else
//! `/usr/share/misc/pci.ids`), prefixed with the maker's word; **its memory** is
//! `mem_info_vram_total` in MiB for AMD, and Intel's driver states none, so its card states none;
//! **its driver** is the name of the `driver` link. `compute_cap` is NVIDIA's figure and is never
//! guessed at: `None`.
//!
//! Start at [`read_cards`], pure over the root it is handed: the inventory names the system's own
//! places (`platform::machine`), a test hands a tree of its own, and no test reads the system's
//! `/sys`. Nothing is executed. Every file is read through `platform::fs::open_regular_within`,
//! which opens a regular file within a size and never waits for a writer, so a FIFO, a device, a
//! huge file, a missing directory or a driver that publishes no file is answered as nothing to
//! list.

use super::types::GpuDevice;
use crate::platform::fs::{open_regular_within, read_array};
use std::collections::{BTreeMap, BTreeSet};
use std::io::Read;
use std::path::{Path, PathBuf};

/// The PCI vendor of AMD's display devices, as ATI left them.
pub(super) const AMD: u16 = 0x1002;
/// The PCI vendor of Intel's display devices.
const INTEL: u16 = 0x8086;
/// The PCI classes of a display device: VGA compatible, 3D controller, and the rest of the class.
/// The class file states six hex digits, of which the top two and a half are these.
const DISPLAY_CLASSES: [u32; 3] = [0x0300, 0x0302, 0x0380];
/// The PCI address Intel's integrated graphics sits at, on every host it is on: the one sign of a
/// processor's own graphics, which no file of its driver states.
const INTEL_INTEGRATED_ADDRESS: &str = "0000:00:02.0";
/// The most bytes read of one file of a card. `sysfs` attributes are pages at most.
const CARD_FILE_LIMIT: u64 = 4 * 1024;
/// The most bytes of the PCI id database. The file is a list of names, and one past this is not a
/// database this reader can use.
const PCI_IDS_LIMIT: u64 = 8 * 1024 * 1024;
/// The `format_revision` of the graphics built into a processor: amdgpu's convention is 1 for a
/// discrete card and 2 or 3 for an APU's.
const INTEGRATED_GPU_METRICS_REVISION: u8 = 2;
/// The byte of the four-byte `gpu_metrics` header that states its format revision, after the two
/// bytes of the structure's size.
const GPU_METRICS_REVISION_BYTE: usize = 2;
/// The words a row's leading text can carry, which make it the name a person reads: Intel's rows
/// name the card first and the codename in the bracket, AMD's rows the other way round.
const FAMILY_WORDS: [&str; 7] = [
    "radeon", "arc", "geforce", "uhd", "iris", "vega", "instinct",
];
/// MiB, for a memory the driver states in bytes.
const MIB: u64 = 1_048_576;

/// The AMD and Intel cards below `sysfs_drm`, named by the first PCI id database of `pci_ids` that
/// can be read. Cards come in the order of their entry names, one per PCI address.
///
/// A root that is not there, a directory that holds no card, a device whose files cannot be read
/// and a file that is not a bounded regular file all answer an empty list, and nothing is waited
/// for. The PCI id database is read once per call, at most [`PCI_IDS_LIMIT`] bytes, and only the
/// rows of the two makers are kept.
pub(crate) fn read_cards(sysfs_drm: &Path, pci_ids: &[&Path]) -> Vec<GpuDevice> {
    let found = card_entries(sysfs_drm);
    if found.is_empty() {
        return Vec::new();
    }
    let ids = pci_ids_names(&read_pci_ids(pci_ids).unwrap_or_default());
    found.iter().filter_map(|card| listed(card, &ids)).collect()
}

/// One `card<N>` entry of the root: the number of its name, the PCI address its `device` link names
/// and the directory that link leads to, where the device's files are.
struct Card {
    number: u32,
    address: String,
    device: PathBuf,
}

/// The card entries of `sysfs_drm`, in the order of their numbers and one per PCI address: a device
/// the kernel reaches from two entries is listed once, at the entry it names first.
fn card_entries(sysfs_drm: &Path) -> Vec<Card> {
    let Ok(entries) = std::fs::read_dir(sysfs_drm) else {
        return Vec::new();
    };
    let mut found: Vec<Card> = entries
        .flatten()
        .filter_map(|entry| card_entry(&entry))
        .collect();
    found.sort_by_key(|card| (card.number, card.address.clone()));
    let mut seen = BTreeSet::new();
    found.retain(|card| seen.insert(card.address.clone()));
    found
}

/// The card of one directory entry of `drm`: `None` for a connector (`card0-DP-1`), a render node
/// (`renderD128`), a bare `card` and an entry whose `device` link is not there.
fn card_entry(entry: &std::fs::DirEntry) -> Option<Card> {
    let number = card_number(&entry.file_name())?;
    let device = entry.path().join("device");
    let address = link_name(&device)?;
    Some(Card {
        number,
        address,
        device,
    })
}

/// The number of a `card<N>` entry: `None` for a name that is not one.
fn card_number(name: &std::ffi::OsStr) -> Option<u32> {
    let digits = name.to_str()?.strip_prefix("card")?;
    digits
        .bytes()
        .all(|byte| byte.is_ascii_digit())
        .then(|| digits.parse().ok())?
}

/// The last name the link at `path` points at, lower-case: the PCI address of a `device` link
/// (`0000:00:08.0`) and the driver's name of a `driver` link (`amdgpu`, `xe`, `i915`). `None` when
/// the path is not a link, is not readable, or does not name a place.
fn link_name(path: &Path) -> Option<String> {
    let target = std::fs::read_link(path).ok()?;
    Some(target.file_name()?.to_str()?.to_ascii_lowercase())
}

/// The card `found` lists: `None` when its ids cannot be read, when it is a device of a maker this
/// reader does not list, when it is no display device, and when it is the graphics of a processor.
fn listed(found: &Card, ids: &PciIds) -> Option<GpuDevice> {
    let vendor = read_u16_hex(&found.device, "vendor")?;
    let word = maker(vendor)?;
    let device_id = read_u16_hex(&found.device, "device")?;
    let class = read_u32_hex(&found.device, "class")?;
    if !DISPLAY_CLASSES.contains(&(class >> 8))
        || is_integrated(vendor, &found.address, &found.device)
    {
        return None;
    }
    Some(GpuDevice {
        name: card_name(word, ids.name(vendor, device_id), device_id),
        memory_mib: vram_mib(vendor, &found.device),
        driver: link_name(&found.device.join("driver")),
        compute_cap: None,
    })
}

/// The word a card of `vendor` is named by, `None` for a vendor this reader does not list. NVIDIA
/// (`0x10de`) is not in it on purpose: `nvidia-smi` stays the source of its cards.
fn maker(vendor: u16) -> Option<&'static str> {
    match vendor {
        AMD => Some("AMD"),
        INTEL => Some("Intel"),
        _ => None,
    }
}

/// Whether to leave the card out because it is the graphics built into a processor.
fn is_integrated(vendor: u16, address: &str, device: &Path) -> bool {
    match vendor {
        AMD => gpu_metrics_revision(device)
            .is_some_and(|revision| revision >= INTEGRATED_GPU_METRICS_REVISION),
        INTEL => address == INTEL_INTEGRATED_ADDRESS,
        _ => false,
    }
}

/// The `format_revision` of the `gpu_metrics` header, the third of its four bytes: `None` when the
/// file is not there, is not a bounded regular file, is shorter than the header, or cannot be read.
fn gpu_metrics_revision(device: &Path) -> Option<u8> {
    let mut file = open_regular_within(&device.join("gpu_metrics"), CARD_FILE_LIMIT).ok()?;
    // The four bytes of the header: u16 structure size, u8 format revision, u8 content revision.
    let header = read_array::<4>(&mut file).ok()?;
    header.get(GPU_METRICS_REVISION_BYTE).copied()
}

/// AMD's device memory in MiB, from the bytes `mem_info_vram_total` states. Intel's driver publishes
/// no file of its card's memory and no path is guessed at one, so an Intel card states none.
fn vram_mib(vendor: u16, device: &Path) -> Option<u64> {
    if vendor != AMD {
        return None;
    }
    let bytes: u64 = bounded_text(device, "mem_info_vram_total")?.parse().ok()?;
    Some(bytes / MIB)
}

/// The number in the file `name` of the directory `dir`, written `0x` and hexadecimal.
fn read_u16_hex(dir: &Path, name: &str) -> Option<u16> {
    u16::from_str_radix(hex_digits(&bounded_text(dir, name)?)?, 16).ok()
}

/// [`read_u16_hex`] for the six digits of a PCI class.
fn read_u32_hex(dir: &Path, name: &str) -> Option<u32> {
    u32::from_str_radix(hex_digits(&bounded_text(dir, name)?)?, 16).ok()
}

/// The digits of a `0x`-prefixed number: `None` for an empty text, one without the prefix, and
/// digits that are none of them hex.
fn hex_digits(text: &str) -> Option<&str> {
    let digits = text.strip_prefix("0x").or(text.strip_prefix("0X"))?;
    if digits.is_empty() || !digits.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return None;
    }
    Some(digits)
}

/// The trimmed text of the file `name` of `dir`, when it is a regular file of at most
/// [`CARD_FILE_LIMIT`] bytes: a FIFO, a device, a directory, a huge file and a missing file are
/// `None`, and none of them is waited for.
fn bounded_text(dir: &Path, name: &str) -> Option<String> {
    let mut file = open_regular_within(&dir.join(name), CARD_FILE_LIMIT).ok()?;
    let mut text = String::new();
    file.read_to_string(&mut text).ok()?;
    Some(text.trim().to_owned())
}

/// The text of the first PCI id database of `paths` that can be read, at most [`PCI_IDS_LIMIT`]
/// bytes; `None` when none of them is there, is not a bounded regular file, or cannot be read.
fn read_pci_ids(paths: &[&Path]) -> Option<String> {
    paths.iter().find_map(|path| {
        let mut file = open_regular_within(path, PCI_IDS_LIMIT).ok()?;
        let mut text = String::new();
        file.read_to_string(&mut text).ok()?;
        Some(text)
    })
}

/// The rows of the two makers, read out of the text of a PCI id database, by vendor and device.
struct PciIds {
    names: BTreeMap<(u16, u16), String>,
}

impl PciIds {
    /// The text the database states for the device `device` of `vendor`, `None` when it carries no
    /// such row.
    fn name(&self, vendor: u16, device: u16) -> Option<&str> {
        self.names.get(&(vendor, device)).map(String::as_str)
    }
}

/// The device rows of the makers [`maker`] lists, from the text of a PCI id database: a vendor line
/// is four hex digits and its name, a device line is one tab, four hex digits and its name, and a
/// subsystem line — two tabs — is not a device. An unindented line that is neither ends the
/// vendor's block, which is what the class section at the end of the file and every comment do.
fn pci_ids_names(text: &str) -> PciIds {
    let mut names = BTreeMap::new();
    let mut vendor: Option<u16> = None;
    for line in text.lines() {
        if let Some((found, device, name)) = listed_device(vendor, line) {
            names.insert((found, device), name);
        } else if !line.starts_with('\t') {
            // An indented line is a row of the vendor block that is open; only the rest of the
            // file's shape — a vendor, a comment, the class section — closes it.
            vendor = vendor_row(line);
        }
    }
    PciIds { names }
}

/// The device row of `line`, with the vendor it falls under, when that vendor is one this reader
/// lists: the database's own id, `0x`-prefixed nowhere, four hex digits wide.
fn listed_device(vendor: Option<u16>, line: &str) -> Option<(u16, u16, String)> {
    let maker = vendor.filter(|found| *found == AMD || *found == INTEL)?;
    let (device, name) = device_row(line)?;
    Some((maker, device, name))
}

/// The id and the text of a tab-indented device row: `None` for a line that is not indented, for a
/// subsystem row (two tabs) and for an id that is not four hex digits.
fn device_row(line: &str) -> Option<(u16, String)> {
    let rest = line.strip_prefix('\t')?;
    if rest.starts_with('\t') {
        return None;
    }
    let (id, name) = id_and_name(rest)?;
    Some((id, name.trim().to_owned()))
}

/// The id of a vendor line: four hex digits and the maker's name. `None` for a comment, a class
/// section (`C 03  03xx - Display controller`) and anything else.
fn vendor_row(line: &str) -> Option<u16> {
    id_and_name(line).map(|(id, _)| id)
}

/// The id and the text of `  `-separated `id  text`, `None` when the id is not four hex digits.
fn id_and_name(text: &str) -> Option<(u16, &str)> {
    let (digits, name) = text.split_once("  ")?;
    if digits.len() != 4 || !digits.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return None;
    }
    u16::from_str_radix(digits, 16).ok().map(|id| (id, name))
}

/// The card's name: the maker's word and the name the database states, and without a row the id the
/// device's own file stated: `AMD graphics card 0x744c`, `Intel graphics card 0x56a0`.
fn card_name(word: &str, found: Option<&str>, device: u16) -> String {
    match found.map(marketing_name).filter(|name| !name.is_empty()) {
        Some(name) => format!("{word} {name}"),
        None => format!("{word} graphics card {device:#06x}"),
    }
}

/// The name a person reads out of a row's text: of a row of the shape `Codename [Marketing name]`
/// (`Navi 31 [Radeon RX 7900 XT/…]`, `Granite Ridge [Radeon 610M]`) the text in the bracket, and of
/// a row whose leading text already names the family (`Arc A770 [DG2-102GF/ACM G10]`,
/// `UHD Graphics 630 [CFL GT2]`) that leading text. A row with no bracket is its own name.
fn marketing_name(text: &str) -> &str {
    let trimmed = text.trim();
    let Some(open) = trimmed.find('[') else {
        return trimmed;
    };
    let before = trimmed[..open].trim_end();
    let inside = trimmed[open + 1..].trim().trim_end_matches(']').trim_end();
    if carries_family_word(before) || inside.is_empty() {
        before
    } else {
        inside
    }
}

/// Whether `text` names a product family: one of its words — split at anything that is neither a
/// letter nor a digit — is one of [`FAMILY_WORDS`]. A substring is not enough: the codename
/// `Monarch` carries no `Arc`.
fn carries_family_word(text: &str) -> bool {
    text.split(|letter: char| !letter.is_alphanumeric())
        .any(|word| {
            FAMILY_WORDS
                .iter()
                .any(|family| word.eq_ignore_ascii_case(family))
        })
}

#[cfg(test)]
mod gpu_sysfs_tests;
