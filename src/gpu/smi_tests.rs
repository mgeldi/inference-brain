//! The isolated driver helper preserves optional metrics and unavailable WDDM allocations.

use super::*;

const BOARD: &str = "0, GPU, 1, 2, 32768, 1024, 31744, 40, 50.0, 575.0";

#[test]
fn fractional_temperatures_from_recent_windows_drivers_keep_the_board_readable() {
    for (value, expected) in [("33.21", 33), ("33.80", 34), ("40", 40)] {
        let sample = parse_gpu_row(&BOARD.replace(", 40,", &format!(", {value},"))).unwrap();
        assert_eq!(sample.temperature_c, expected);
        assert_eq!(sample.memory_total_mib, 32768);
    }
    for value in ["[N/A]", "NaN", "inf", "-0.5", "999999999999"] {
        assert_eq!(temperature_c(value), None);
    }
}

#[test]
fn extended_metrics_are_optional_and_the_throttle_mask_is_hexadecimal() {
    let row = parse_gpu_row(&format!("{BOARD}, 3030, 14001, 0x0000000000000400")).unwrap();
    assert_eq!(row.graphics_clock_mhz, Some(3030));
    assert_eq!(row.memory_clock_mhz, Some(14001));
    assert_eq!(row.throttle_mask, Some(1024));
    for row in [BOARD.to_owned(), format!("{BOARD}, [N/A], [N/A], [N/A]")] {
        let sample = parse_gpu_row(&row).unwrap();
        assert_eq!(sample.graphics_clock_mhz, None);
        assert_eq!(sample.throttle_mask, None);
        assert_eq!(sample.memory_used_mib, 1024);
    }
}

#[test]
fn an_unattributed_process_is_unknown_and_not_a_zero_allocation() {
    let rows = parse_process_rows("1234, [N/A]\n");
    assert_eq!(memory_for_pid(&rows, Some(Pid::from(1234))), None);
    let rows = parse_process_rows("1234, 0\n");
    assert_eq!(memory_for_pid(&rows, Some(Pid::from(1234))), Some(0));
}
