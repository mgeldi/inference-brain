//! The cards of the hardware inventory as `nvidia-smi` prints them, down to the engine build each
//! one takes: the compute-capability column is read when it is there, reads as not stated when a
//! driver has no such column or prints something else, and the stated figures choose the build
//! of Strata's engine. The capability is a string on the wire and an absent key reads as `None`.
use super::*;
use crate::product::recipes::{StrataVariant, VariantRefusal, strata_variant};
use crate::product::{ComputeCap, DriverVersion};

/// The variant for the first card of an inventory read from `csv`.
fn variant_of(csv: &str) -> Result<StrataVariant, VariantRefusal> {
    let cards = parse_gpu_rows(csv);
    let card = &cards[0];
    strata_variant(card.driver_version(), card.compute_cap)
}

#[test]
fn the_capability_column_is_read_as_the_fourth_figure_of_a_row() {
    let cards = parse_gpu_rows(
        "NVIDIA GeForce RTX 5090, 32768, 615.78, 12.0\nNVIDIA GeForce RTX 3060, 12288, 580.65.06, 8.6\n",
    );
    assert_eq!(cards.len(), 2);
    assert_eq!(cards[0].compute_cap, Some(ComputeCap::new(12, 0)));
    assert_eq!(cards[0].driver_version(), Some(DriverVersion::new(615, 78)));
    assert_eq!(cards[1].compute_cap, Some(ComputeCap::new(8, 6)));
    assert_eq!(cards[1].driver_version(), Some(DriverVersion::new(580, 65)));
}

#[test]
fn a_missing_or_garbage_capability_column_reads_as_not_stated() {
    // An older driver: three columns. A newer one that cannot say: a bracketed word, an empty
    // column, a number of the wrong shape.
    for row in [
        "NVIDIA GTX, 8192, 470.1",
        "NVIDIA GTX, 8192, 470.1, [N/A]",
        "NVIDIA GTX, 8192, 470.1, [Not Supported]",
        "NVIDIA GTX, 8192, 470.1,",
        "NVIDIA GTX, 8192, 470.1, 8",
        "NVIDIA GTX, 8192, 470.1, 8.6.1",
    ] {
        let cards = parse_gpu_rows(row);
        assert_eq!(cards.len(), 1, "{row}");
        assert_eq!(cards[0].compute_cap, None, "{row}");
        assert_eq!(cards[0].memory_mib, Some(8192), "{row}");
        assert_eq!(cards[0].driver.as_deref(), Some("470.1"), "{row}");
    }
}

#[test]
fn the_cards_of_the_acceptance_list_choose_their_build_from_the_text_nvidia_smi_prints() {
    assert_eq!(
        variant_of("NVIDIA GeForce RTX 5090, 32768, 615.78, 12.0"),
        Ok(StrataVariant::Cuda13)
    );
    assert_eq!(
        variant_of("NVIDIA GeForce RTX 3060, 12288, 580.65, 8.6"),
        Ok(StrataVariant::Cuda13)
    );
    assert_eq!(
        variant_of("NVIDIA GeForce GTX 1080, 8192, 575.51, 6.1"),
        Ok(StrataVariant::Cuda12)
    );
    let refusal = variant_of("NVIDIA GeForce RTX 3060, 12288, 570.86, 8.6").unwrap_err();
    assert!(refusal.to_string().contains("575.51"), "{refusal}");
}

#[test]
fn an_old_driver_without_the_capability_column_is_told_to_update_to_the_floor() {
    let refusal = variant_of("NVIDIA GeForce GTX 1080, 8192, 470.1").unwrap_err();
    assert_eq!(
        refusal,
        VariantRefusal::DriverTooOld {
            found: DriverVersion::new(470, 1),
            floor: DriverVersion::new(575, 51),
        }
    );
    assert!(refusal.to_string().contains("575.51"), "{refusal}");
}

#[test]
fn a_driver_without_the_capability_column_never_gets_a_build_guessed() {
    assert_eq!(
        variant_of("NVIDIA GeForce GTX 1080, 8192, 575.51"),
        Err(VariantRefusal::CapabilityUnknown)
    );
    assert_eq!(
        variant_of("NVIDIA GeForce GTX 1080, 8192, [N/A], 6.1"),
        Err(VariantRefusal::DriverUnknown)
    );
}

#[test]
fn the_capability_is_a_string_on_the_wire_and_an_absent_key_reads_as_not_stated() {
    let card = &parse_gpu_rows("NVIDIA GeForce RTX 5090, 32768, 615.78, 12.0")[0];
    let written = serde_json::to_value(card).unwrap();
    assert_eq!(
        written,
        serde_json::json!({
            "name": "NVIDIA GeForce RTX 5090",
            "memory_mib": 32768,
            "driver": "615.78",
            "compute_cap": "12.0",
        })
    );
    let unstated = serde_json::to_value(&parse_gpu_rows("NVIDIA GTX, 8192, 470.1")[0]).unwrap();
    assert_eq!(unstated["compute_cap"], serde_json::Value::Null);
    let before_the_field: GpuDevice =
        serde_json::from_str(r#"{"name":"NVIDIA GTX","memory_mib":8192,"driver":"470.1"}"#)
            .unwrap();
    assert_eq!(before_the_field.compute_cap, None);
    let read: GpuDevice = serde_json::from_value(written).unwrap();
    assert_eq!(read.compute_cap, Some(ComputeCap::new(12, 0)));
}

#[test]
fn display_adapters_add_their_amd_cards_behind_the_other_sources() {
    let adapter = |name: &str, bytes: u64| crate::platform::machine::DisplayAdapter {
        name: name.into(),
        hardware_id: r"PCI\VEN_1002&DEV_744C".into(),
        memory_bytes: Some(bytes),
    };
    let facts = HostFacts {
        path: std::ffi::OsString::new(),
        sysfs: SysfsRoots::default(),
        adapters: vec![
            adapter("AMD Radeon(TM) Graphics", 2 << 30),
            adapter("AMD Radeon RX 7900 XTX", 24 << 30),
            adapter("AMD Radeon RX 6800", 16 << 30),
        ],
    };
    let cards = inspect_hardware(&facts).gpu;
    let names: Vec<&str> = cards.iter().map(|card| card.name.as_str()).collect();
    assert_eq!(names, ["AMD Radeon RX 7900 XTX", "AMD Radeon RX 6800"]);
}

/// Reads this machine's registry and `nvidia-smi`: on a PC with an NVIDIA card and the graphics of
/// an AMD processor the inventory lists the NVIDIA card alone. Run by hand on such a PC.
#[test]
#[ignore = "reads the real registry and starts nvidia-smi of the machine"]
fn live_inventory_of_this_machine_lists_no_processor_graphics() {
    let cards = inspect_hardware(&HostFacts::of_this_system()).gpu;
    eprintln!("{cards:?}");
    assert!(cards.iter().all(|card| !card.name.ends_with("Graphics")));
}
