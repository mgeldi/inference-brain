//! The walk over the adapters, against a registry of the test's own: two readers over a map.
use super::*;
use std::collections::HashMap;

const KEY_AMD: &str = r"System\CurrentControlSet\Control\Video\{B126CD77}\0000";
const KEY_NVIDIA: &str = r"System\CurrentControlSet\Control\Video\{B126CD72}\0000";
const GIB: u64 = 1 << 30;

/// A registry of text values and numbers, by key and value name.
#[derive(Default)]
struct Registry {
    text: HashMap<(String, String), String>,
    number: HashMap<(String, String), u64>,
}

impl Registry {
    fn text(mut self, key: &str, value: &str, text: &str) -> Self {
        self.text.insert((key.into(), value.into()), text.into());
        self
    }

    fn number(mut self, key: &str, value: &str, number: u64) -> Self {
        self.number.insert((key.into(), value.into()), number);
        self
    }

    /// An `\Device\Video<N>` entry that leads to `target`.
    fn device(self, n: u64, target: &str) -> Self {
        self.text(VIDEO_MAP, &format!(r"\Device\Video{n}"), target)
    }

    /// An adapter key with its three values.
    fn adapter(self, key: &str, name: &str, id: &str, memory: Option<u64>) -> Self {
        let this = self
            .text(key, "DriverDesc", name)
            .text(key, "MatchingDeviceId", id);
        match memory {
            Some(bytes) => this.number(key, "HardwareInformation.qwMemorySize", bytes),
            None => this,
        }
    }

    fn read(&self) -> Vec<DisplayAdapter> {
        let key = |key: &str, value: &str| (key.to_owned(), value.to_owned());
        adapters_with(
            |k, v| self.text.get(&key(k, v)).cloned(),
            |k, v| self.number.get(&key(k, v)).copied(),
        )
    }
}

fn target(guid: &str, output: &str) -> String {
    format!(r"\Registry\Machine\System\CurrentControlSet\Control\Video\{guid}\{output}")
}

/// The shape of the machine this was written on: a BasicDisplay entry, the processor's graphics
/// with five outputs and an NVIDIA card with four.
fn this_machine() -> Registry {
    let mut registry = Registry::default()
        .number(VIDEO_MAP, "MaxObjectNumber", 13)
        .device(
            4,
            r"\REGISTRY\MACHINE\SYSTEM\ControlSet001\Services\BasicDisplay",
        )
        .adapter(
            KEY_AMD,
            "AMD Radeon(TM) Graphics",
            r"PCI\VEN_1002&DEV_13C0&SUBSYS_364E1849&REV_CB",
            Some(2 * GIB),
        )
        .adapter(
            KEY_NVIDIA,
            "NVIDIA GeForce RTX 5090",
            r"pci\ven_10de&dev_2b85",
            Some(32 * GIB - (1 << 20)),
        );
    for (n, output) in (5..=9).zip(["0000", "0001", "0002", "0003", "0004"]) {
        registry = registry.device(n, &target("{B126CD77}", output));
    }
    for (n, output) in (10..=13).zip(["0000", "0001", "0002", "0003"]) {
        registry = registry.device(n, &target("{B126CD72}", output));
    }
    registry
}

#[test]
fn this_machines_registry_lists_both_adapters_once() {
    let found = this_machine().read();
    assert_eq!(found.len(), 2);
    assert_eq!(found[0].name, "AMD Radeon(TM) Graphics");
    assert_eq!(
        found[0].hardware_id,
        r"PCI\VEN_1002&DEV_13C0&SUBSYS_364E1849&REV_CB"
    );
    assert_eq!(found[0].memory_bytes, Some(2 * GIB));
    assert_eq!(found[1].name, "NVIDIA GeForce RTX 5090");
    assert_eq!(found[1].memory_bytes, Some(32 * GIB - (1 << 20)));
}

#[test]
fn two_entries_that_lead_to_one_adapter_list_it_once() {
    let registry = this_machine()
        .device(0, &target("{B126CD77}", "0000"))
        .device(1, &target("{b126cd77}", "0000").to_uppercase());
    assert_eq!(registry.read().len(), 2);
}

#[test]
fn a_value_that_is_missing_is_none_in_its_field() {
    let registry = Registry::default()
        .number(VIDEO_MAP, "MaxObjectNumber", 0)
        .device(0, &target("{B126CD77}", "0000"))
        .text(KEY_AMD, "DriverDesc", "AMD Radeon RX 7900 XTX");
    let found = registry.read();
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].hardware_id, "");
    assert_eq!(found[0].memory_bytes, None);
}

#[test]
fn the_32_bit_memory_alone_is_not_read() {
    let registry = Registry::default()
        .number(VIDEO_MAP, "MaxObjectNumber", 0)
        .device(0, &target("{B126CD77}", "0000"))
        .adapter(KEY_AMD, "AMD Radeon RX 6800", r"PCI\VEN_1002", None)
        .number(KEY_AMD, "HardwareInformation.MemorySize", 0xFFF0_0000);
    assert_eq!(registry.read()[0].memory_bytes, None);
}

#[test]
fn an_adapter_without_a_name_is_skipped() {
    let registry = Registry::default()
        .number(VIDEO_MAP, "MaxObjectNumber", 0)
        .device(0, &target("{B126CD77}", "0000"));
    assert!(registry.read().is_empty());
    assert!(registry.text(KEY_AMD, "DriverDesc", "  ").read().is_empty());
}

#[test]
fn a_huge_max_object_number_reads_no_more_than_the_cap() {
    let mut registry = this_machine().number(VIDEO_MAP, "MaxObjectNumber", 1_000_000);
    registry = registry
        .device(MAX_OBJECTS, &target("{FFFF}", "0000"))
        .adapter(
            r"System\CurrentControlSet\Control\Video\{FFFF}\0000",
            "AMD Beyond The Cap",
            r"PCI\VEN_1002",
            Some(16 * GIB),
        );
    assert_eq!(registry.read().len(), 2);
}

#[test]
fn a_target_that_is_not_an_adapters_first_output_is_skipped() {
    for path in [
        r"\REGISTRY\MACHINE\SYSTEM\ControlSet001\Services\BasicDisplay",
        r"\Registry\Machine\System\CurrentControlSet\Control\Video\{B126CD77}\0001",
        r"\Registry\Machine\System\CurrentControlSet\Control\Video\B126CD77\0000",
        r"\Registry\Machine\System\CurrentControlSet\Services\Video\{B126CD77}\0000",
        r"\Registry\User\System\CurrentControlSet\Control\Video\{B126CD77}\0000",
        r"System\CurrentControlSet\Control\Video\{B126CD77}\0000",
        "",
    ] {
        assert_eq!(adapter_key(path), None, "{path}");
    }
}

#[test]
fn the_real_registry_answers_without_failing() {
    // Whatever this machine lists, the walk returns a list and each adapter has a name.
    assert!(adapters().iter().all(|adapter| !adapter.name.is_empty()));
}
