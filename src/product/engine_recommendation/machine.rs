//! The facts of this machine that the recommendation reads: which graphics cards it has (maker,
//! name and memory) and how much system memory. Read from the product's hardware inventory; a test
//! builds one by hand.
//!
//! The inventory lists the cards `nvidia-smi` reports and, on Linux, the AMD and Intel cards of
//! `sysfs` (`product::gpu_sysfs`), so a card whose name names no other maker is NVIDIA's. A name
//! that does name another maker is honoured — the reader of those cards writes the maker's word at
//! the front of every name it makes — so a new reader of new makers needs no change here. The name
//! is kept beside the maker because the pair recommendation looks the card's memory bandwidth up by
//! it (`product::pairs::gpus`).

use crate::backend_kind::{BackendKind, EngineProfile, GpuNeed, GpuVendor};
use crate::product::{ComputeCap, HardwareInventory};

const MIB: u64 = 1024 * 1024;

/// One graphics card.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Card {
    pub(crate) vendor: GpuVendor,
    /// The name the inventory reports, e.g. `NVIDIA GeForce RTX 5090`: what the bandwidth of the
    /// card is looked up by (`product::pairs::gpus`).
    pub(crate) name: String,
    /// Device memory in MiB, when the inventory states it.
    pub(crate) memory_mib: Option<u64>,
    /// The compute capability the driver reports (`12.0`), when it does: an engine built for one
    /// architecture is judged by it ([`Machine::runs`]).
    pub(crate) compute_cap: Option<ComputeCap>,
}

/// The facts of one PC.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Machine {
    pub(crate) cards: Vec<Card>,
    /// System memory in MiB, when the inventory states it.
    pub(crate) ram_mib: Option<u64>,
    /// The cards are the graphics built into the processor (`HardwareInventory::processor_graphics`):
    /// their bandwidth is not the class of their size.
    pub(crate) processor_graphics: bool,
}

impl Machine {
    /// The machine the inventory describes.
    pub(crate) fn of(inventory: &HardwareInventory) -> Self {
        Self {
            cards: inventory
                .gpu
                .iter()
                .map(|card| Card {
                    vendor: vendor_of(&card.name),
                    name: card.name.clone(),
                    memory_mib: card.memory_mib,
                    compute_cap: card.compute_cap,
                })
                .collect(),
            ram_mib: inventory.memory_bytes.map(|bytes| bytes / MIB),
            processor_graphics: inventory.processor_graphics,
        }
    }

    /// The memory of the largest card of any maker: what a measurement's card is compared with.
    pub(crate) fn largest_card_mib(&self) -> Option<u64> {
        self.cards.iter().filter_map(|card| card.memory_mib).max()
    }

    /// The name of the card with the most memory, `None` when the machine states no card with a
    /// memory: what the pair recommendation looks a card's bandwidth up by
    /// (`product::pairs::gpus`). Two cards of the same memory: the later of the inventory.
    pub(crate) fn largest_card_name(&self) -> Option<&str> {
        self.cards
            .iter()
            .filter(|card| card.memory_mib.is_some())
            .max_by_key(|card| card.memory_mib)
            .map(|card| card.name.as_str())
    }

    /// How many cards the inventory lists, of any maker.
    pub(crate) fn card_count(&self) -> usize {
        self.cards.len()
    }

    /// The cards `profile` can use.
    pub(crate) fn usable_cards(&self, profile: &EngineProfile) -> Vec<&Card> {
        self.cards
            .iter()
            .filter(|card| profile.vendors.is_empty() || profile.vendors.contains(&card.vendor))
            .collect()
    }

    /// Whether `kind`'s engine can run on a card of this PC: any card, for a kind that names no
    /// architecture, else a card whose reported capability is that architecture's. **A card that
    /// reports none is not taken for it**, as the install recipe refuses it: Basalt stops the start
    /// on any card but Blackwell, so nothing is recommended on a card nobody can name.
    pub(crate) fn runs(&self, kind: BackendKind) -> bool {
        kind.card_architecture().is_none_or(|wanted| {
            (self.cards.iter())
                .any(|card| card.compute_cap.map(|cap| (cap.major, cap.minor)) == Some(wanted))
        })
    }

    /// Whether `profile` has a card to run on, or does not need one.
    pub(crate) fn satisfies(&self, profile: &EngineProfile) -> bool {
        profile.gpu == GpuNeed::Optional || !self.usable_cards(profile).is_empty()
    }
}

/// The maker a card name names; NVIDIA's when it names none (see the module header).
fn vendor_of(name: &str) -> GpuVendor {
    let name = name.to_ascii_lowercase();
    let names = |words: &[&str]| words.iter().any(|word| name.contains(word));
    if names(&["radeon", "amd", "instinct"]) {
        GpuVendor::Amd
    } else if names(&["intel", "arc "]) {
        GpuVendor::Intel
    } else if names(&["apple"]) {
        GpuVendor::Apple
    } else {
        GpuVendor::Nvidia
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::product::GpuDevice;

    fn inventory(cards: &[(&str, u64)], ram_gib: u64) -> HardwareInventory {
        HardwareInventory {
            memory_bytes: Some(ram_gib * 1024 * MIB),
            gpu: cards
                .iter()
                .map(|(name, memory_mib)| GpuDevice {
                    name: (*name).to_owned(),
                    memory_mib: Some(*memory_mib),
                    driver: None,
                    compute_cap: None,
                })
                .collect(),
            ..HardwareInventory::default()
        }
    }

    #[test]
    fn a_card_that_names_no_maker_is_nvidias_because_the_inventory_is_read_with_nvidia_smi() {
        let machine = Machine::of(&inventory(&[("NVIDIA GeForce RTX 4090", 24_576)], 64));
        assert_eq!(machine.cards[0].vendor, GpuVendor::Nvidia);
        assert_eq!(machine.largest_card_mib(), Some(24_576));
        assert_eq!(machine.ram_mib, Some(65_536));
        let unnamed = Machine::of(&inventory(&[("A100-SXM4-40GB", 40_960)], 64));
        assert_eq!(unnamed.cards[0].vendor, GpuVendor::Nvidia);
    }

    #[test]
    fn a_name_that_names_another_maker_is_honoured() {
        let machine = Machine::of(&inventory(
            &[
                ("AMD Radeon RX 7900 XTX", 24_576),
                ("Intel Arc A770", 16_384),
            ],
            32,
        ));
        assert_eq!(machine.cards[0].vendor, GpuVendor::Amd);
        assert_eq!(machine.cards[1].vendor, GpuVendor::Intel);
        assert_eq!(machine.largest_card_mib(), Some(24_576));
    }

    #[test]
    fn every_name_the_sysfs_reader_writes_is_classified_to_its_maker() {
        // The names `product::gpu_sysfs` writes: the marketing names of a PCI row, and the fallback
        // of a card the PCI database did not name. Every one begins with the maker's word.
        let machine = Machine::of(&inventory(
            &[
                ("AMD Radeon RX 7900 XT/7900 XTX/7900 GRE/7900M", 24_576),
                ("AMD Radeon 610M", 2_048),
                ("AMD graphics card 0x744c", 24_576),
                ("Intel Arc A770", 16_384),
                ("Intel Arc A750", 8_192),
                ("Intel UHD Graphics 630", 1_024),
                ("Intel graphics card 0x56a0", 8_192),
            ],
            32,
        ));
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
                GpuVendor::Intel,
            ]
        );
        assert_eq!(machine.largest_card_mib(), Some(24_576));
    }

    #[test]
    fn a_machine_without_a_card_satisfies_only_an_engine_that_does_not_need_one() {
        use crate::backend_kind::BackendKind;
        let bare = Machine::of(&inventory(&[], 16));
        assert!(bare.satisfies(&BackendKind::LlamaCpp.capabilities().profile));
        assert!(!bare.satisfies(&BackendKind::Strata.capabilities().profile));
        assert_eq!(bare.largest_card_mib(), None);
    }

    #[test]
    fn a_card_of_another_maker_does_not_satisfy_an_nvidia_engine() {
        use crate::backend_kind::BackendKind;
        let amd = Machine::of(&inventory(&[("AMD Radeon RX 7900 XTX", 24_576)], 32));
        assert!(!amd.satisfies(&BackendKind::Vllm.capabilities().profile));
        assert!(amd.satisfies(&BackendKind::LlamaCpp.capabilities().profile));
        assert_eq!(
            amd.usable_cards(&BackendKind::LlamaCpp.capabilities().profile)
                .len(),
            1
        );
    }
}
