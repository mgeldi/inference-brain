//! The figures of a card read from the text `nvidia-smi` prints: a well-formed one reads, anything
//! else is an error (which the inventory turns into "not stated"), and the capability crosses the
//! wire as the text it was read from.
use super::*;

#[test]
fn a_compute_capability_reads_as_major_dot_minor_and_orders_as_numbers() {
    let cap = |text: &str| text.parse::<ComputeCap>().unwrap();
    assert_eq!(cap("12.0"), ComputeCap::new(12, 0));
    assert_eq!(cap("8.6"), ComputeCap::new(8, 6));
    assert_eq!(cap("6.1").to_string(), "6.1");
    assert!(cap("8.9") < cap("12.0"));
    assert!(cap("8.6") < cap("8.9"));
}

#[test]
fn text_that_is_not_a_compute_capability_is_an_error() {
    for text in [
        "", "12", ".5", "8.", "8.6.1", "-8.6", "+8.6", " 8.6", "8.6 ", "[N/A]", "N/A", "8,6",
        "300.0", "8.300", "x.y",
    ] {
        assert_eq!(
            text.parse::<ComputeCap>(),
            Err(GpuFactError::ComputeCap {
                text: text.to_owned()
            }),
            "{text:?}"
        );
    }
}

#[test]
fn a_driver_version_keeps_major_and_minor_and_drops_the_patch() {
    let driver = |text: &str| text.parse::<DriverVersion>().unwrap();
    assert_eq!(driver("615.78"), DriverVersion::new(615, 78));
    assert_eq!(driver("580.65.06"), DriverVersion::new(580, 65));
    assert_eq!(driver("570"), DriverVersion::new(570, 0));
    assert_eq!(driver("580.65.06").to_string(), "580.65");
    assert!(driver("575.51") < driver("580.65"));
    assert!(driver("580.9") < driver("580.65"));
    assert!(driver("580.65.06") >= driver("580.65"));
}

#[test]
fn text_that_is_not_a_driver_version_is_an_error() {
    for text in [
        "",
        ".",
        "580.",
        ".65",
        "a.b",
        "580.65.06.1",
        "580.65.x",
        "[N/A]",
        " 580.65",
        "-1.0",
        "99999999999.0",
    ] {
        assert_eq!(
            text.parse::<DriverVersion>(),
            Err(GpuFactError::Driver {
                text: text.to_owned()
            }),
            "{text:?}"
        );
    }
}

#[test]
fn the_errors_name_the_text_and_the_shape_expected() {
    assert_eq!(
        "n/a".parse::<ComputeCap>().unwrap_err().to_string(),
        "`n/a` is not a compute capability such as `8.6`"
    );
    assert_eq!(
        "n/a".parse::<DriverVersion>().unwrap_err().to_string(),
        "`n/a` is not an NVIDIA driver version such as `580.65`"
    );
}

#[test]
fn a_compute_capability_is_a_string_on_the_wire() {
    let cap = ComputeCap::new(12, 0);
    assert_eq!(serde_json::to_string(&cap).unwrap(), "\"12.0\"");
    assert_eq!(
        serde_json::from_str::<ComputeCap>("\"8.6\"").unwrap(),
        ComputeCap::new(8, 6)
    );
    assert!(serde_json::from_str::<ComputeCap>("\"garbage\"").is_err());
    assert!(serde_json::from_str::<ComputeCap>("12.0").is_err());
}
