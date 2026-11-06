//! The AMD and Intel cards of a `sysfs` tree, read over a root of the test's own: the shape of a
//! real PC (an AMD iGPU beside an NVIDIA card), a discrete AMD card, Intel at both its addresses,
//! connectors, a missing PCI id database, and files that are not files. Nothing here reads the
//! system's own `/sys`, and nothing is executed.
//!
//! The tree is built with symbolic links, so the fixture and the tests that use it are Unix; the
//! reading of the PCI id database and the naming of a card are pure over text and run everywhere.

use super::*;
use crate::backend_kind::GpuVendor;
use crate::product::engine_recommendation::Machine;
use crate::product::{GpuDevice, HardwareInventory};
use crate::testkit::TempDir;
#[cfg(unix)]
use crate::testkit::finishes;
#[cfg(unix)]
use crate::testkit::make_fifo;
#[cfg(unix)]
use std::path::{Path, PathBuf};

/// MiB, for the memory a card states in bytes.
#[cfg(unix)]
const MIB: u64 = 1_048_576;
/// The 24 GiB of a Navi 31 card, in bytes, as `mem_info_vram_total` states them.
#[cfg(unix)]
const VRAM_24_GIB: u64 = 24_576 * MIB;
/// The 2 GiB of the Radeon 610M of the PC this fixture is the shape of.
#[cfg(unix)]
const VRAM_2_GIB: u64 = 2_048 * MIB;

/// The device text of the PCI id database the fixtures write: AMD's rows, whose marketing name is
/// in the bracket, Intel's rows, whose marketing name stands before it, and a maker this reader
/// does not list.
const PCI_IDS: &str = "\
# PCI ids of the test's own
# Version: 2026-11-03
C 03  03xx - Display controller
\tV 00  VGA compatible controller
\tV 02  3D controller
1002  Advanced Micro Devices, Inc. [AMD/ATI]
\t744c  Navi 31 [Radeon RX 7900 XT/7900 XTX/7900 GRE/7900M]
\t\t1002 0700  Navi 31 XT Reference PCB
\t13c0  Granite Ridge [Radeon 610M]
10de  NVIDIA Corporation
\t2b85  GB202 [GeForce RTX 5090]
8086  Intel Corporation
\t56a0  Arc A770 [DG2-102GF/ACM G10]
\t\t8086 4100  Arc A770
\t56a1  Arc A750 [DG2-102GF/ACM G10]
\ta780  UHD Graphics 630 [CFL GT2]
";

/// One `card<N>` entry of a fixture tree.
#[cfg(unix)]
#[derive(Clone, Copy)]
struct Card<'a> {
    /// The entry's name in `drm`: `card0`.
    number: &'a str,
    /// The PCI address its `device` link leads to: `0000:00:08.0`.
    address: &'a str,
    /// The text of its `vendor` file: `0x1002`.
    vendor: &'a str,
    /// The text of its `device` file: `0x744c`.
    device: &'a str,
    /// The text of its `class` file: `0x030000`.
    class: &'a str,
    /// The name of the driver its `driver` link leads to: `amdgpu`.
    driver: &'a str,
    /// The `gpu_metrics` format revision, when the driver publishes the file.
    metrics: Option<u8>,
    /// The bytes `mem_info_vram_total` states, when the driver publishes the file.
    vram_bytes: Option<u64>,
}

/// A `sysfs` of the test's own: `drm/card<N>` entries whose `device` link leads to a PCI directory
/// below `pci`, and the driver directories below `drivers`, as the kernel links them.
#[cfg(unix)]
struct Sysfs {
    root: PathBuf,
}

#[cfg(unix)]
impl Sysfs {
    fn new(temp: &TempDir) -> Self {
        let root = temp.join("sys");
        std::fs::create_dir_all(root.join("drm")).unwrap();
        Self { root }
    }

    /// The DRM root to hand [`read_cards`].
    fn drm(&self) -> PathBuf {
        self.root.join("drm")
    }

    /// The `card<number>` entry, linked to the PCI directory of `address`, with the files the
    /// `Card` states. The PCI directory is answered, so a test can write more into it.
    fn card(&self, card: &Card<'_>) -> PathBuf {
        let device = self.root.join("pci").join(card.address);
        std::fs::create_dir_all(&device).unwrap();
        let entry = self.root.join("drm").join(card.number);
        std::fs::create_dir_all(&entry).unwrap();
        std::os::unix::fs::symlink(format!("../../pci/{}", card.address), entry.join("device"))
            .unwrap();
        for (name, text) in [
            ("vendor", card.vendor),
            ("device", card.device),
            ("class", card.class),
        ] {
            std::fs::write(device.join(name), format!("{text}\n")).unwrap();
        }
        self.driver(&device, card.driver);
        if let Some(revision) = card.metrics {
            // The header of `gpu_metrics`: u16 structure size, u8 format revision, u8 content revision.
            std::fs::write(device.join("gpu_metrics"), [120, 0, revision, 1]).unwrap();
        }
        if let Some(bytes) = card.vram_bytes {
            std::fs::write(device.join("mem_info_vram_total"), format!("{bytes}\n")).unwrap();
        }
        device
    }

    /// The `driver` link of a PCI directory, to a driver directory of this tree. A directory that
    /// is reached by two `card` entries is linked once.
    fn driver(&self, device: &Path, name: &str) {
        let link = device.join("driver");
        if link.symlink_metadata().is_ok() {
            return;
        }
        let driver = self.root.join("drivers").join(name);
        std::fs::create_dir_all(&driver).unwrap();
        std::os::unix::fs::symlink(format!("../../drivers/{name}"), device.join("driver")).unwrap();
    }

    /// A connector entry, as the kernel makes them: `card0-DP-1`, no device of its own.
    fn connector(&self, name: &str) {
        std::fs::create_dir_all(self.root.join("drm").join(name)).unwrap();
    }

    /// The PCI id database of the fixture, at a path of this tree.
    fn pci_ids(&self, text: &str) -> PathBuf {
        let path = self.root.join("pci.ids");
        std::fs::write(&path, text).unwrap();
        path
    }
}

/// The discrete AMD card of a fixture: `744c`, `gpu_metrics` format revision 1, 24 GiB.
#[cfg(unix)]
const DISCRETE_AMD: Card<'_> = Card {
    number: "card1",
    address: "0000:03:00.0",
    vendor: "0x1002",
    device: "0x744c",
    class: "0x030200",
    driver: "amdgpu",
    metrics: Some(1),
    vram_bytes: Some(VRAM_24_GIB),
};

/// The integrated graphics of a Ryzen desktop processor, as on the PC this fixture is the shape of:
/// `13c0` at `0000:00:08.0`, `gpu_metrics` format revision 2, 2 GiB.
#[cfg(unix)]
const AMD_IGPU: Card<'_> = Card {
    number: "card0",
    address: "0000:00:08.0",
    vendor: "0x1002",
    device: "0x13c0",
    class: "0x030000",
    driver: "amdgpu",
    metrics: Some(2),
    vram_bytes: Some(VRAM_2_GIB),
};

/// The NVIDIA card of the same PC: this reader never lists it (`nvidia-smi` stays its source).
#[cfg(unix)]
const NVIDIA: Card<'_> = Card {
    number: "card1",
    address: "0000:01:00.0",
    vendor: "0x10de",
    device: "0x2b85",
    class: "0x030000",
    driver: "nvidia",
    metrics: None,
    vram_bytes: None,
};

/// Intel's integrated graphics, at the address it is always at.
#[cfg(unix)]
const INTEL_INTEGRATED: Card<'_> = Card {
    number: "card0",
    address: "0000:00:02.0",
    vendor: "0x8086",
    device: "0xa780",
    class: "0x030000",
    driver: "i915",
    metrics: None,
    vram_bytes: None,
};

/// An Arc card on a slot of its own, driven by `xe`.
#[cfg(unix)]
const INTEL_ARC: Card<'_> = Card {
    number: "card2",
    address: "0000:05:00.0",
    vendor: "0x8086",
    device: "0x56a0",
    class: "0x030200",
    driver: "xe",
    metrics: None,
    vram_bytes: None,
};

#[cfg(unix)]
#[test]
fn this_pcs_shape_lists_no_amd_card() {
    let temp = TempDir::new("gpu-sysfs");
    let sysfs = Sysfs::new(&temp);
    sysfs.card(&AMD_IGPU);
    sysfs.card(&NVIDIA);
    sysfs.connector("card0-DP-1");
    let ids = sysfs.pci_ids(PCI_IDS);

    // The Radeon 610M is the processor's own graphics (`gpu_metrics` format revision 2) and the
    // GeForce is NVIDIA's: a PC of this shape has no card for this reader to list.
    let cards = read_cards(&sysfs.drm(), &[&ids]);
    assert!(cards.is_empty(), "{cards:?}");
}

#[cfg(unix)]
#[test]
fn a_discrete_amd_card_is_listed_by_name_memory_and_driver() {
    let temp = TempDir::new("gpu-sysfs");
    let sysfs = Sysfs::new(&temp);
    sysfs.card(&DISCRETE_AMD);
    let ids = sysfs.pci_ids(PCI_IDS);

    let cards = read_cards(&sysfs.drm(), &[&ids]);
    assert_eq!(cards.len(), 1, "{cards:?}");
    assert_eq!(
        cards[0].name,
        "AMD Radeon RX 7900 XT/7900 XTX/7900 GRE/7900M"
    );
    assert_eq!(cards[0].memory_mib, Some(24_576));
    assert_eq!(cards[0].driver.as_deref(), Some("amdgpu"));
    // The compute capability is NVIDIA's figure: a card of another maker states none.
    assert_eq!(cards[0].compute_cap, None);
}

#[cfg(unix)]
#[test]
fn an_amd_card_without_gpu_metrics_counts_as_discrete() {
    let temp = TempDir::new("gpu-sysfs");
    let sysfs = Sysfs::new(&temp);
    let device = sysfs.card(&Card {
        metrics: None,
        ..DISCRETE_AMD
    });
    let ids = sysfs.pci_ids(PCI_IDS);

    let cards = read_cards(&sysfs.drm(), &[&ids]);
    assert_eq!(cards.len(), 1, "{cards:?}");
    assert_eq!(
        cards[0].name,
        "AMD Radeon RX 7900 XT/7900 XTX/7900 GRE/7900M"
    );
    assert_eq!(cards[0].memory_mib, Some(24_576));
    // The file there and its revision 1 is a discrete card too: only 2 and up is an APU.
    std::fs::write(device.join("gpu_metrics"), [120, 0, 1, 0]).unwrap();
    assert_eq!(read_cards(&sysfs.drm(), &[&ids]).len(), 1);
}

#[cfg(unix)]
#[test]
fn an_intel_card_at_the_integrated_address_is_left_out_and_an_arc_is_listed_without_memory() {
    let temp = TempDir::new("gpu-sysfs");
    let sysfs = Sysfs::new(&temp);
    sysfs.card(&INTEL_INTEGRATED);
    sysfs.card(&INTEL_ARC);
    let ids = sysfs.pci_ids(PCI_IDS);

    let cards = read_cards(&sysfs.drm(), &[&ids]);
    assert_eq!(cards.len(), 1, "{cards:?}");
    assert_eq!(cards[0].name, "Intel Arc A770");
    // Intel publishes no file of its card memory: nothing is guessed at one.
    assert_eq!(cards[0].memory_mib, None);
    assert_eq!(cards[0].driver.as_deref(), Some("xe"));
}

#[cfg(unix)]
#[test]
fn connectors_a_render_node_and_nvidia_are_ignored() {
    let temp = TempDir::new("gpu-sysfs");
    let sysfs = Sysfs::new(&temp);
    sysfs.card(&NVIDIA);
    sysfs.connector("card0-DP-1");
    sysfs.connector("card1-HDMI-A-1");
    sysfs.connector("renderD128");
    sysfs.connector("card");
    let ids = sysfs.pci_ids(PCI_IDS);

    let cards = read_cards(&sysfs.drm(), &[&ids]);
    assert!(cards.is_empty(), "{cards:?}");
}

#[cfg(unix)]
#[test]
fn a_device_whose_class_is_no_display_class_is_left_out() {
    let temp = TempDir::new("gpu-sysfs");
    let sysfs = Sysfs::new(&temp);
    // A USB controller of an AMD chipset: a display class is `0x0300`, `0x0302` or `0x0380`.
    sysfs.card(&Card {
        class: "0x0c0330",
        ..DISCRETE_AMD
    });
    let ids = sysfs.pci_ids(PCI_IDS);

    let cards = read_cards(&sysfs.drm(), &[&ids]);
    assert!(cards.is_empty(), "{cards:?}");
}

#[cfg(unix)]
#[test]
fn a_device_reached_by_two_card_entries_is_listed_once() {
    let temp = TempDir::new("gpu-sysfs");
    let sysfs = Sysfs::new(&temp);
    sysfs.card(&DISCRETE_AMD);
    // The same PCI address, reached a second time from a later entry of `drm`.
    sysfs.card(&Card {
        number: "card5",
        ..DISCRETE_AMD
    });
    let ids = sysfs.pci_ids(PCI_IDS);

    assert_eq!(read_cards(&sysfs.drm(), &[&ids]).len(), 1);
}

#[cfg(unix)]
#[test]
fn without_the_pci_id_database_the_name_names_the_ids_that_were_read() {
    let temp = TempDir::new("gpu-sysfs");
    let sysfs = Sysfs::new(&temp);
    sysfs.card(&DISCRETE_AMD);
    sysfs.card(&INTEL_ARC);
    let ids = sysfs.pci_ids(PCI_IDS);
    let cards = read_cards(&sysfs.drm(), &[&ids]);
    assert_eq!(cards.len(), 2, "{cards:?}");
    assert_eq!(
        cards[0].name,
        "AMD Radeon RX 7900 XT/7900 XTX/7900 GRE/7900M"
    );
    assert_eq!(cards[1].name, "Intel Arc A770");
    // No database to read: the name is the id the device's own file stated.
    let missing = temp.join("no-pci.ids");
    let cards = read_cards(&sysfs.drm(), &[&missing]);
    assert_eq!(cards[0].name, "AMD graphics card 0x744c");
    assert_eq!(cards[1].name, "Intel graphics card 0x56a0");
    // A database that carries the vendor and not the device names the card the same way.
    let bare = sysfs.pci_ids("1002  Advanced Micro Devices, Inc. [AMD/ATI]\n");
    let cards = read_cards(&sysfs.drm(), &[&bare]);
    assert_eq!(cards[0].name, "AMD graphics card 0x744c");
    assert_eq!(cards[1].name, "Intel graphics card 0x56a0");
}

#[cfg(unix)]
#[test]
fn a_fifo_or_a_huge_file_at_a_card_reads_as_no_card_and_is_not_waited_for() {
    let temp = TempDir::new("gpu-sysfs");
    let sysfs = Sysfs::new(&temp);
    let device = sysfs.card(&DISCRETE_AMD);
    let ids = sysfs.pci_ids(PCI_IDS);
    assert_eq!(read_cards(&sysfs.drm(), &[&ids]).len(), 1);

    // A FIFO where the vendor id is read: only a regular file is opened, so nothing waits for a
    // writer that would never come, and the card reads as unknown.
    std::fs::remove_file(device.join("vendor")).unwrap();
    let fifo = device.join("vendor");
    make_fifo(&fifo);
    let drm = sysfs.drm();
    let database = ids.clone();
    let cards = finishes("the read of a card whose id file is a FIFO", move || {
        read_cards(&drm, &[&database])
    });
    assert!(cards.is_empty(), "{cards:?}");

    // The same card under a file past the bound of one card's file: refused before it is read.
    std::fs::remove_file(&fifo).unwrap();
    std::fs::write(&fifo, "0x1002\n".repeat(64 * 1024)).unwrap();
    let cards = read_cards(&sysfs.drm(), &[&ids]);
    assert!(cards.is_empty(), "{cards:?}");
}

#[cfg(unix)]
#[test]
fn a_huge_pci_id_database_leaves_the_names_to_the_fallback() {
    let temp = TempDir::new("gpu-sysfs");
    let sysfs = Sysfs::new(&temp);
    sysfs.card(&DISCRETE_AMD);
    let ids = sysfs.pci_ids(PCI_IDS);
    assert_eq!(read_cards(&sysfs.drm(), &[&ids]).len(), 1);

    // Past the 8 MiB of the database: no names, so the ids the card files state are the name.
    std::fs::write(
        &ids,
        "# a database nobody scans to the end\n".repeat(300_000),
    )
    .unwrap();
    assert!(std::fs::metadata(&ids).unwrap().len() > 8 * 1024 * 1024);
    let cards = read_cards(&sysfs.drm(), &[&ids]);
    assert_eq!(cards[0].name, "AMD graphics card 0x744c");
}

#[test]
fn a_root_that_is_not_there_lists_no_cards() {
    let temp = TempDir::new("gpu-sysfs");
    let cards = read_cards(&temp.join("no-such-drm"), &[&temp.join("no-such-pci.ids")]);
    assert!(cards.is_empty(), "{cards:?}");
}

#[test]
fn the_pci_ids_text_gives_the_name_of_a_vendor_and_its_device() {
    let ids = pci_ids_names(PCI_IDS);
    assert_eq!(
        ids.name(0x1002, 0x744c),
        Some("Navi 31 [Radeon RX 7900 XT/7900 XTX/7900 GRE/7900M]")
    );
    assert_eq!(
        ids.name(0x8086, 0x56a0),
        Some("Arc A770 [DG2-102GF/ACM G10]")
    );
    assert_eq!(ids.name(0x8086, 0xa780), Some("UHD Graphics 630 [CFL GT2]"));
    // A subsystem line (two tabs) is not a device row, and a maker this reader does not list is
    // not read at all.
    assert_eq!(ids.name(0x1002, 0x0700), None);
    assert_eq!(ids.name(0x10de, 0x2b85), None);
    assert_eq!(ids.name(0x8086, 0x56a2), None);
    // A file of nothing but comments and a class section carries no device at all.
    assert_eq!(
        pci_ids_names("# pci.ids\n\nC 03  03xx - Display controller\n").name(0x1002, 0x744c),
        None
    );
}

#[test]
fn a_codename_row_is_named_by_its_bracket_text_and_a_family_row_by_its_own() {
    // AMD's rows name the codename first and the marketing name in the bracket.
    assert_eq!(
        marketing_name("Navi 31 [Radeon RX 7900 XT/7900 XTX/7900 GRE/7900M]"),
        "Radeon RX 7900 XT/7900 XTX/7900 GRE/7900M"
    );
    assert_eq!(marketing_name("Granite Ridge [Radeon 610M]"), "Radeon 610M");
    // Intel's rows carry the marketing name before the bracket, which names the codename.
    assert_eq!(marketing_name("Arc A770 [DG2-102GF/ACM G10]"), "Arc A770");
    assert_eq!(
        marketing_name("UHD Graphics 630 [CFL GT2]"),
        "UHD Graphics 630"
    );
    assert_eq!(marketing_name("Navi 21 [Radeon RX 6800]"), "Radeon RX 6800");
    assert_eq!(marketing_name("3D controller"), "3D controller");
    assert_eq!(marketing_name("  Spaced name  "), "Spaced name");
    assert_eq!(marketing_name("[]"), "");
    assert_eq!(marketing_name("[Radeon X]"), "Radeon X");
}

#[test]
fn the_name_starts_with_the_maker_and_falls_back_to_the_ids_that_were_read() {
    assert_eq!(
        card_name("AMD", Some("Navi 31 [Radeon RX 7900 XT/7900 XTX]"), 0x744c),
        "AMD Radeon RX 7900 XT/7900 XTX"
    );
    assert_eq!(
        card_name("Intel", Some("Arc A770 [DG2-102GF/ACM G10]"), 0x56a0),
        "Intel Arc A770"
    );
    assert_eq!(card_name("AMD", None, 0x744c), "AMD graphics card 0x744c");
    assert_eq!(
        card_name("Intel", None, 0x56a0),
        "Intel graphics card 0x56a0"
    );
    // An id of three digits is written as four, as the PCI database writes it.
    assert_eq!(
        card_name("Intel", Some(""), 0xa02),
        "Intel graphics card 0x0a02"
    );
}

/// The inventory of cards named `names`, each with 24 GiB of memory.
fn inventory(names: &[&str]) -> HardwareInventory {
    HardwareInventory {
        gpu: names
            .iter()
            .map(|name| GpuDevice {
                name: (*name).to_owned(),
                memory_mib: Some(24_576),
                driver: None,
                compute_cap: None,
            })
            .collect(),
        ..HardwareInventory::default()
    }
}

#[test]
fn every_name_this_reader_makes_is_classified_to_its_maker() {
    let machine = Machine::of(&inventory(&[
        "AMD Radeon RX 7900 XT/7900 XTX/7900 GRE/7900M",
        "AMD Radeon 610M",
        "AMD graphics card 0x744c",
        "Intel Arc A770",
        "Intel UHD Graphics 630",
        "Intel graphics card 0x56a0",
    ]));
    let makers: Vec<GpuVendor> = machine.cards.iter().map(|card| card.vendor).collect();
    assert_eq!(
        makers,
        vec![
            GpuVendor::Amd,
            GpuVendor::Amd,
            GpuVendor::Amd,
            GpuVendor::Intel,
            GpuVendor::Intel,
            GpuVendor::Intel,
        ]
    );
}
