//! The isolated driver helper preserves optional metrics and unavailable WDDM allocations.

use super::*;
use std::sync::atomic::{AtomicUsize, Ordering};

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

#[test]
fn a_family_process_listed_without_its_memory_holds_an_unknown_amount_not_zero() {
    // `nvidia-smi --query-compute-apps` under WDDM: the engine is named, its memory is `[N/A]`.
    // Read as zero, the start's memory check judged a switch against the free memory alone, as if
    // the running model stayed on the card.
    let me = Pid::from(std::process::id());
    let listed = parse_compute_apps(&format!("{me}, [N/A]\n4, 512\nnot a row\n"));
    assert_eq!(
        listed,
        vec![(me, None), (Pid::from(4), Some(Mib::from(512)))]
    );
    assert_eq!(family_holding(&listed, me), None);
    let measured = parse_compute_apps(&format!("{me}, 20000\n"));
    assert_eq!(family_holding(&measured, me), Some(Mib::from(20_000)));
    // A process of another family with no figure says nothing about this model's holding.
    let foreign = parse_compute_apps("4, [N/A]\n");
    assert_eq!(family_holding(&foreign, me), Some(Mib::from(0)));
}

/// Windows reads the board through `nvidia-smi` only, so the running energy counter is the
/// query's last column; without it no answer of a model was measured there.
#[test]
fn the_energy_counter_is_read_from_the_last_column_and_unknown_without_one() {
    let row = parse_gpu_row(&format!("{BOARD}, 3030, 14001, 0x0, 123456789")).unwrap();
    assert_eq!(row.energy_mj, Some(123_456_789));
    for row in [
        BOARD.to_owned(),
        format!("{BOARD}, 3030, 14001, 0x0, [N/A]"),
    ] {
        assert_eq!(parse_gpu_row(&row).unwrap().energy_mj, None);
    }
}

#[test]
fn a_driver_that_refuses_the_energy_counter_keeps_the_clocks_and_is_not_asked_again() {
    // 621.14: "Field "total_energy_consumption" is not a valid field to query." refuses the line.
    let kept = AtomicUsize::new(0);
    let mut asked = Vec::new();
    let mut driver = |query: &str| {
        asked.push(query.to_owned());
        if query.ends_with("total_energy_consumption") {
            Err(GpuError::Failed("not a valid field to query".into()))
        } else {
            Ok(format!("{BOARD}, 3030, 14001, 0x0000000000000400"))
        }
    };
    let line = board_query_with(&kept, &mut driver).unwrap();
    let row = parse_gpu_row(&line).unwrap();
    assert_eq!(row.graphics_clock_mhz, Some(3030), "the clocks stay");
    assert_eq!(row.throttle_mask, Some(1024), "the throttle reasons stay");
    assert_eq!(row.energy_mj, None);
    board_query_with(&kept, &mut driver).unwrap();
    assert_eq!(asked.len(), 3, "the refused query is asked once: {asked:?}");
    assert_eq!(kept.load(Ordering::Relaxed), 1);
    // A driver that refuses the clocks too answers the fields every driver knows.
    let old = AtomicUsize::new(0);
    let line = board_query_with(&old, |query| {
        if query.ends_with("power.limit") {
            Ok(BOARD.to_owned())
        } else {
            Err(GpuError::Failed("unknown field".into()))
        }
    })
    .unwrap();
    assert_eq!(parse_gpu_row(&line).unwrap().memory_total_mib, 32768);
}

/// A driver reset (TDR) makes `nvidia-smi` refuse every query for a moment. That sample is lost,
/// and nothing more: the next one asks the full query again and keeps the clocks and the counter.
#[test]
fn a_driver_that_refuses_every_query_for_a_moment_loses_no_field_for_good() {
    let kept = AtomicUsize::new(0);
    let resetting = board_query_with(&kept, |_| {
        Err(GpuError::Failed(
            "couldn't communicate with the NVIDIA driver".into(),
        ))
    });
    assert!(matches!(resetting, Err(GpuError::Failed(_))));
    assert_eq!(kept.load(Ordering::Relaxed), 0, "no level is kept");
    let mut asked = Vec::new();
    let line = board_query_with(&kept, |query| {
        asked.push(query.to_owned());
        Ok(format!("{BOARD}, 3030, 14001, 0x0, 123456789"))
    })
    .unwrap();
    assert_eq!(asked.len(), 1);
    assert!(asked[0].ends_with("total_energy_consumption"));
    assert_eq!(parse_gpu_row(&line).unwrap().energy_mj, Some(123_456_789));
}
