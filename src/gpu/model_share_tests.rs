//! The model's share on a synthetic board: reported where the host lists it, the rise of the load
//! where it does not (WDDM), the estimate without a baseline; always within what is in use.

use super::model_share::{LaunchBaseline, ModelShare, ShareReading};
use crate::protocol::gpu::{GpuBoardDto, GpuDto, GpuUnavailableDto, ModelShareDto, ShareSource};
use crate::units::Generation;
use crate::units::Pid;

/// A 32 GiB card with `used` MiB in use, the model's process on it, and `listed` its memory.
fn board(used: u32, listed: Option<u32>) -> GpuDto {
    GpuDto::Board(Box::new(GpuBoardDto {
        available: true,
        cached: false,
        index: 0,
        name: "Synthetic Board".into(),
        gpu_utilization_pct: 0,
        memory_utilization_pct: 0,
        memory_total_mib: 32_607,
        memory_used_mib: used,
        memory_free_mib: 32_607 - used,
        temperature_c: 40,
        power_draw_w: 30.0,
        power_limit_w: 600.0,
        model_pid: Some(Pid::from(4_242)),
        model_memory_mib: listed,
        model_rss_mib: None,
        model_mapped_mib: None,
        model_disk_only_mib: None,
        approval_pid: None,
        approval_memory_mib: None,
        share: ModelShareDto::default(),
        graphics_clock_mhz: None,
        memory_clock_mhz: None,
        throttle: None,
        energy_mj: None,
        processes: None,
    }))
}

fn share(gpu: &GpuDto) -> ModelShareDto {
    match gpu {
        GpuDto::Board(board) => board.share,
        GpuDto::Unavailable(_) | GpuDto::Pending(_) => ModelShareDto::default(),
    }
}

/// A launch whose spawn found 30 607 MiB free (2 000 MiB in use) and 20 000 MiB of RAM in use.
fn reading(ready: bool, ram_used: u64) -> ShareReading {
    ShareReading {
        generation: Some(Generation::from(1)),
        ready,
        baseline: LaunchBaseline {
            card_free_mib: Some(30_607),
            ram_used_mib: Some(20_000),
        },
        ram_used_mib: Some(ram_used),
        estimate_card_mib: Some(25_000),
        estimate_ram_mib: Some(0),
    }
}

#[test]
fn a_listed_holding_is_the_share_as_reported() {
    let mut gpu = board(22_000, Some(19_500));
    ModelShare::default().attribute(&mut gpu, &reading(true, 21_000));
    assert_eq!(share(&gpu).model_share_mib, Some(19_500));
    assert_eq!(share(&gpu).model_share_source, Some(ShareSource::Reported));
}

#[test]
fn without_per_process_figures_the_share_is_the_rise_of_the_load() {
    let mut tracker = ModelShare::default();
    let mut loading = board(12_000, None);
    tracker.attribute(&mut loading, &reading(false, 26_000));
    assert_eq!(
        share(&loading).model_share_mib,
        Some(10_000),
        "grows while it loads"
    );

    let mut ready = board(21_000, None);
    tracker.attribute(&mut ready, &reading(true, 30_000));
    let ready = share(&ready);
    assert_eq!(ready.model_share_mib, Some(19_000));
    assert_eq!(ready.model_share_source, Some(ShareSource::LoadRise));
    assert_eq!(ready.model_ram_share_mib, Some(10_000));
    assert_eq!(ready.model_ram_share_source, Some(ShareSource::LoadRise));

    // A program started after the model was ready is another program's, not the model's.
    let mut later = board(29_000, None);
    tracker.attribute(&mut later, &reading(true, 34_000));
    assert_eq!(share(&later).model_share_mib, Some(19_000));
    assert_eq!(share(&later).model_ram_share_mib, Some(10_000));
}

/// WIN-295: under WDDM the card lists no memory per process, but the engine's working set is read:
/// system memory is that figure (mapped model pages in RAM included), the card stays the rise.
#[test]
fn a_read_working_set_is_the_ram_share_where_the_card_lists_none() {
    let mut gpu = board(21_000, None);
    if let GpuDto::Board(board) = &mut gpu {
        board.model_rss_mib = Some(11_700);
    }
    ModelShare::default().attribute(&mut gpu, &reading(true, 31_500));
    let share = share(&gpu);
    assert_eq!(share.model_ram_share_mib, Some(11_700));
    assert_eq!(share.model_ram_share_source, Some(ShareSource::Reported));
    assert_eq!(share.model_share_source, Some(ShareSource::LoadRise));
}

#[test]
fn a_new_launch_measures_its_own_rise() {
    let mut tracker = ModelShare::default();
    tracker.attribute(&mut board(21_000, None), &reading(true, 30_000));
    let next = ShareReading {
        generation: Some(Generation::from(2)),
        ..reading(true, 24_000)
    };
    let mut gpu = board(9_000, None);
    tracker.attribute(&mut gpu, &next);
    assert_eq!(share(&gpu).model_share_mib, Some(7_000));
    assert_eq!(share(&gpu).model_ram_share_mib, Some(4_000));
}

#[test]
fn without_a_baseline_the_estimate_stands_in_within_the_use() {
    let no_baseline = ShareReading {
        baseline: LaunchBaseline::default(),
        ..reading(true, 21_000)
    };
    let mut gpu = board(21_000, None);
    ModelShare::default().attribute(&mut gpu, &no_baseline);
    assert_eq!(
        share(&gpu).model_share_mib,
        Some(21_000),
        "clamped to the use"
    );
    assert_eq!(share(&gpu).model_share_source, Some(ShareSource::Estimate));
}

#[test]
fn no_model_and_no_board_carry_no_share() {
    let mut idle = board(2_000, None);
    if let GpuDto::Board(board) = &mut idle {
        board.model_pid = None;
    }
    ModelShare::default().attribute(&mut idle, &reading(true, 20_000));
    assert_eq!(share(&idle), ModelShareDto::default());
    let text = serde_json::to_string(&idle).unwrap();
    assert!(!text.contains("model_share"), "{text}");

    let mut unreadable = GpuDto::Unavailable(GpuUnavailableDto::new("no driver"));
    ModelShare::default().attribute(&mut unreadable, &reading(true, 20_000));
    assert_eq!(share(&unreadable), ModelShareDto::default());
}

#[test]
fn the_share_is_on_the_wire_with_its_source() {
    let mut gpu = board(21_000, None);
    ModelShare::default().attribute(&mut gpu, &reading(true, 30_000));
    let value = serde_json::to_value(&gpu).unwrap();
    assert_eq!(value["model_share_mib"], 19_000);
    assert_eq!(value["model_share_source"], "load_rise");
    assert_eq!(value["model_ram_share_mib"], 10_000);
    assert_eq!(value["model_memory_mib"], serde_json::Value::Null);
}
