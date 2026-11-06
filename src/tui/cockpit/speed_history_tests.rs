//! The one-second speed history: pushing, the window, seeding from the daemon's 5 s samples,
//! and the live energy per token.

use super::model::ViewModel;
use super::speed_history::{
    Agg, CAPACITY, ChartData, Counters, Finished, Grid, SPARK_BARS, Sample, SpeedHistory, bucketed,
    grid, held_axis, nice_ceiling,
};
use super::state::SpeedWindow;
use crate::tui::{AppState, DashboardData};
use serde_json::json;

const HISTORY: &str = include_str!("../../../tests/fixtures/tui/telemetry-history.json");
const RUNNING: &str = include_str!("../../../tests/fixtures/tui/running.json");

/// The last sample of the fixture history and of the running fixture: `NOW` in Unix ms.
const NOW_MS: u64 = 1_893_499_200_000;

fn sample(t_ms: u64, decode_tps: f64) -> Sample {
    Sample {
        t_ms,
        decode_tps: Some(decode_tps),
        prompt_tps: Some(0.0),
        gpu_util: Some(50.0),
        power_w: Some(300.0),
    }
}

fn counters(energy_mj: u64, generated: u64) -> Option<Counters> {
    Some(Counters {
        energy_mj,
        generated,
    })
}

#[test]
fn a_second_holds_one_sample_and_the_later_look_wins() {
    let mut history = SpeedHistory::default();
    history.push(sample(10_000, 100.0), None);
    history.push(sample(10_400, 110.0), None);
    history.push(sample(11_000, 120.0), None);
    let all = history.window(SpeedWindow::OneHour);
    assert_eq!(all.len(), 2);
    assert_eq!(all[0].decode_tps, Some(110.0));
    assert_eq!(all[1].t_ms, 11_000);
}

#[test]
fn a_clock_stepping_back_adds_nothing() {
    let mut history = SpeedHistory::default();
    history.push(sample(20_000, 1.0), None);
    history.push(sample(15_000, 2.0), None);
    let all = history.window(SpeedWindow::OneHour);
    assert_eq!(all.len(), 1);
    assert_eq!(all[0].decode_tps, Some(1.0));
}

#[test]
fn gaps_stay_gaps() {
    let mut history = SpeedHistory::default();
    history.push(sample(1_000, 1.0), None);
    history.push(sample(9_000, 2.0), None);
    let times: Vec<u64> = history
        .window(SpeedWindow::OneHour)
        .iter()
        .map(|s| s.t_ms)
        .collect();
    assert_eq!(times, [1_000, 9_000]);
}

#[test]
fn the_hour_is_capped_at_3600_samples_and_drops_the_oldest() {
    let mut history = SpeedHistory::default();
    for second in 0..(CAPACITY as u64 + 50) {
        history.push(sample(second * 1_000, second as f64), None);
    }
    let all = history.window(SpeedWindow::OneHour);
    assert_eq!(all.len(), CAPACITY);
    assert_eq!(all[0].t_ms, 50_000);
    assert_eq!(all[CAPACITY - 1].t_ms, (CAPACITY as u64 + 49) * 1_000);
}

#[test]
fn windows_count_back_from_the_newest_sample() {
    let mut history = SpeedHistory::default();
    for second in 0..1_000u64 {
        history.push(sample(second * 1_000, 1.0), None);
    }
    assert_eq!(history.window(SpeedWindow::OneMin).len(), 60);
    assert_eq!(history.window(SpeedWindow::TenMin).len(), 600);
    assert_eq!(history.window(SpeedWindow::OneHour).len(), 1_000);
    assert_eq!(
        history.window(SpeedWindow::OneMin)[0].t_ms,
        (999 - 59) * 1_000
    );
    assert!(
        SpeedHistory::default()
            .window(SpeedWindow::OneMin)
            .is_empty()
    );
}

#[test]
fn reset_forgets_samples_and_counters() {
    let mut history = SpeedHistory::default();
    for second in 0..30u64 {
        history.push(
            sample(second * 1_000, 1.0),
            counters(second * 500_000, second * 10),
        );
    }
    assert!(history.joules_per_token().is_some());
    history.reset();
    assert!(history.window(SpeedWindow::OneHour).is_empty());
    assert_eq!(history.joules_per_token(), None);
}

#[test]
fn energy_per_token_reads_the_last_ten_seconds() {
    let mut history = SpeedHistory::default();
    // 5 J and 1 token every second: 5 J/tok.
    for second in 0..=12u64 {
        history.push(
            sample(second * 1_000, 1.0),
            counters(second * 5_000, second),
        );
    }
    let joules = history.joules_per_token().expect("ten seconds of counters");
    assert!((joules - 5.0).abs() < 1e-9, "{joules}");
}

#[test]
fn energy_per_token_goes_when_the_counters_stop_while_time_goes_on() {
    let mut history = SpeedHistory::default();
    for second in 0..=12u64 {
        history.push(
            sample(second * 1_000, 1.0),
            counters(second * 5_000, second),
        );
    }
    assert!(history.joules_per_token().is_some());
    // Samples keep coming (the model was stopped, the GPU was lent) with no counters: the
    // figure stays for the twenty seconds the newest reading may lag, then it goes.
    for second in 13..=32u64 {
        history.push(sample(second * 1_000, 0.0), None);
    }
    assert!(history.joules_per_token().is_some(), "20 s is still fresh");
    history.push(sample(33_000, 0.0), None);
    assert_eq!(history.joules_per_token(), None, "counters that vanished");

    // A history that was seeded and then goes quiet does not keep a figure either.
    let mut seeded = SpeedHistory::default();
    assert!(seeded.seed(HISTORY, Some(3)));
    assert!(seeded.joules_per_token().is_some());
    seeded.push(sample(NOW_MS + 25_000, 0.0), None);
    assert_eq!(seeded.joules_per_token(), None);
}

#[test]
fn one_snapshot_without_counters_does_not_clear_the_readings() {
    let mut history = SpeedHistory::default();
    for second in 0..=12u64 {
        history.push(
            sample(second * 1_000, 1.0),
            counters(second * 5_000, second),
        );
    }
    // A single snapshot that carries no counters (a blip in the GPU read) is skipped ...
    history.push(sample(13_000, 1.0), None);
    let joules = history.joules_per_token().expect("the readings are kept");
    assert!((joules - 5.0).abs() < 1e-9, "{joules}");
    // ... and the next one with counters carries the reading on from where it was.
    history.push(sample(14_000, 1.0), counters(14 * 5_000, 14));
    let joules = history.joules_per_token().expect("still measuring");
    assert!((joules - 5.0).abs() < 1e-9, "{joules}");
}

#[test]
fn energy_per_token_needs_ten_seconds_and_a_token() {
    let mut history = SpeedHistory::default();
    for second in 0..=8u64 {
        history.push(
            sample(second * 1_000, 1.0),
            counters(second * 5_000, second),
        );
    }
    assert_eq!(history.joules_per_token(), None, "only 8 s of counters");

    let mut idle = SpeedHistory::default();
    for second in 0..=12u64 {
        idle.push(sample(second * 1_000, 0.0), counters(second * 5_000, 7));
    }
    assert_eq!(idle.joules_per_token(), None, "no token was generated");
}

#[test]
fn counters_that_go_backwards_start_the_reading_over() {
    let mut history = SpeedHistory::default();
    for second in 0..=12u64 {
        history.push(
            sample(second * 1_000, 1.0),
            counters(second * 5_000, second),
        );
    }
    // The model restarted: both counters are small again.
    history.push(sample(13_000, 1.0), counters(100, 1));
    assert_eq!(history.joules_per_token(), None);
}

// ---- seeding ----------------------------------------------------------------------------------

#[test]
fn seed_expands_five_second_samples_into_seconds() {
    let mut history = SpeedHistory::default();
    assert!(history.seed(HISTORY, Some(3)));
    let all = history.window(SpeedWindow::OneHour);
    // 720 samples of 5 s, an hour in all.
    assert_eq!(all.len(), CAPACITY);
    assert_eq!(all[0].t_ms, 1_893_495_601_000);
    assert_eq!(all[CAPACITY - 1].t_ms, NOW_MS);
    assert!(
        all.windows(2)
            .all(|pair| pair[1].t_ms == pair[0].t_ms + 1_000)
    );
    // The last daemon sample decodes 128.0 tok/s and covers the five seconds before NOW.
    assert_eq!(all[CAPACITY - 1].decode_tps, Some(128.0));
    assert_eq!(all[CAPACITY - 5].decode_tps, Some(128.0));
    assert_eq!(all[CAPACITY - 6].decode_tps, Some(0.0));
    assert_eq!(all[CAPACITY - 1].gpu_util, Some(80.0));
    assert_eq!(all[CAPACITY - 1].power_w, Some(180.0));
}

#[test]
fn seed_keeps_null_unknown_and_gaps_open() {
    let history_json = json!({
        "interval_ms": 5000,
        "generation": 7,
        "samples": [
            {"t_ms": 100_000, "decode_tps": null, "prompt_tps": 5.0, "gpu_util": 10, "power_w": null},
            {"t_ms": 130_000, "decode_tps": 40.0, "prompt_tps": null, "gpu_util": null, "power_w": 90.5},
        ]
    })
    .to_string();
    let mut history = SpeedHistory::default();
    assert!(history.seed(&history_json, Some(7)));
    let all = history.window(SpeedWindow::OneHour);
    // Two samples of five seconds each; the 25 s between them stay empty.
    assert_eq!(all.len(), 10);
    assert_eq!(all[0].t_ms, 96_000);
    assert_eq!(all[4].t_ms, 100_000);
    assert_eq!(all[5].t_ms, 126_000);
    assert_eq!(all[0].decode_tps, None);
    assert_eq!(all[0].prompt_tps, Some(5.0));
    assert_eq!(all[0].power_w, None);
    assert_eq!(all[9].prompt_tps, None);
    assert_eq!(all[9].gpu_util, None);
    assert_eq!(all[9].power_w, Some(90.5));
}

#[test]
fn seed_ignores_another_lifecycle_and_junk() {
    for generation in [Some(4), None] {
        let mut history = SpeedHistory::default();
        assert!(!history.seed(HISTORY, generation), "{generation:?}");
        assert!(history.window(SpeedWindow::OneHour).is_empty());
    }
    let mut history = SpeedHistory::default();
    assert!(!history.seed("error: HTTP 404", Some(3)));
    assert!(!history.seed("{\"generation\": 3}", Some(3)));
    assert!(!history.seed("{\"generation\": 3, \"samples\": []}", Some(3)));
    // A history that names no lifecycle cannot be checked against one.
    assert!(!history.seed("{\"samples\": [{\"t_ms\": 5000}]}", Some(3)));
    assert!(history.window(SpeedWindow::OneHour).is_empty());
}

#[test]
fn live_samples_win_over_seeded_ones() {
    let mut history = SpeedHistory::default();
    history.push(sample(NOW_MS - 2_000, 999.0), None);
    history.push(sample(NOW_MS - 1_000, 998.0), None);
    assert!(history.seed(HISTORY, Some(3)));
    let all = history.window(SpeedWindow::OneMin);
    let at = |t_ms: u64| {
        all.iter()
            .find(|s| s.t_ms == t_ms)
            .expect("a sample")
            .decode_tps
    };
    assert_eq!(at(NOW_MS - 2_000), Some(999.0));
    assert_eq!(at(NOW_MS - 1_000), Some(998.0));
    assert_eq!(at(NOW_MS - 3_000), Some(128.0));
    assert_eq!(at(NOW_MS), Some(128.0));
    let all = history.window(SpeedWindow::OneHour);
    assert!(all.windows(2).all(|pair| pair[0].t_ms < pair[1].t_ms));
    assert_eq!(all.len(), CAPACITY);
}

/// The running fixture's own counters, as `Cockpit::ingest` reads them.
fn live_counters() -> (u64, Counters) {
    let mut state = AppState::loading();
    state.ingest(DashboardData::from_dashboard(RUNNING));
    let vm = ViewModel::build(&state, NOW_MS + 1_000);
    let energy_mj = vm
        .gpu
        .as_ref()
        .and_then(|gpu| gpu.energy_mj)
        .expect("energy");
    let generated = vm
        .session
        .as_ref()
        .and_then(|s| s.generated)
        .expect("generated");
    (
        vm.now_ms,
        Counters {
            energy_mj,
            generated,
        },
    )
}

#[test]
fn energy_per_token_continues_from_the_seeded_history() {
    let mut history = SpeedHistory::default();
    assert!(history.seed(HISTORY, Some(3)));
    // The history alone: 10 s of counters ending at NOW.
    let seeded = history.joules_per_token().expect("seeded counters");
    // The synthetic final 10 s contain 600 J prefill + 900 J decode over 640 output tokens.
    let expected = 1_500.0 / 640.0;
    assert!((seeded - expected).abs() < 1e-6, "{seeded} vs {expected}");

    // The first live snapshot, a second later, carries on from it without a jump.
    let (t_ms, counters) = live_counters();
    history.push(sample(t_ms, 128.0), Some(counters));
    let live = history.joules_per_token().expect("live counters");
    assert!((live - seeded).abs() / seeded < 0.1, "{live} vs {seeded}");
}

// ---- the chart's data -------------------------------------------------------------------------

fn samples_at(seconds: &[u64], decode: f64, prompt: f64) -> Vec<Sample> {
    seconds
        .iter()
        .map(|second| Sample {
            t_ms: 100_000 + second * 1_000,
            decode_tps: Some(decode),
            prompt_tps: Some(prompt),
            gpu_util: Some(40.0),
            power_w: None,
        })
        .collect()
}

fn close(actual: f64, expected: f64) {
    assert!(
        (actual - expected).abs() < 1e-9,
        "{actual} is not {expected}"
    );
}

#[test]
fn the_chart_keeps_the_axes_and_the_true_peaks() {
    let mut samples = samples_at(&[0, 1, 2], 150.0, 3_000.0);
    samples[1].decode_tps = Some(300.0);
    samples[1].prompt_tps = Some(6_000.0);
    let chart = ChartData::build(&samples, SpeedWindow::OneMin);
    // The axes end at a round number above the highest rate: 300 tok/s of decode reads as a
    // 300 axis (1, 1.5, 2, 2.5, 3, 4, 5, 6, 8), 6,000 of prompt as 6,000.
    close(chart.decode_max, 300.0);
    close(chart.prompt_max, 6_000.0);
    close(chart.window_s, 60.0);
    assert_eq!(chart.peak_decode, Some(300.0));
    assert_eq!(chart.peak_prompt, Some(6_000.0));
    assert_eq!(chart.samples, 3);
}

#[test]
fn the_chart_of_no_samples_has_nothing_to_draw() {
    let chart = ChartData::build(&[], SpeedWindow::TenMin);
    assert!(chart.spark.iter().all(Option::is_none));
    assert!(!chart.has_data());
    assert_eq!(chart.samples, 0);
    assert_eq!(chart.peak_decode, None);
    assert_eq!(chart.peak_prompt, None);
    assert_eq!(chart.hour_peak, None);
    assert!(!chart.gpu_known);
    close(chart.window_s, 600.0);
}

#[test]
fn a_chart_of_only_zero_rates_scales_to_a_unit_axis() {
    let chart = ChartData::build(&samples_at(&[0, 1], 0.0, 0.0), SpeedWindow::OneMin);
    close(chart.decode_max, 1.0);
    assert_eq!(chart.peak_decode, Some(0.0));
    assert_eq!(chart.peak_prompt, Some(0.0));
}

#[test]
fn a_window_has_data_only_when_some_rate_is_above_zero() {
    // An idle loaded model reports zero rates for the whole window: known, but nothing to draw.
    let idle = ChartData::build(&samples_at(&[0, 1, 2], 0.0, 0.0), SpeedWindow::OneMin);
    assert!(!idle.has_data());
    // One second of decoding makes the window worth a chart, and so does a prompt alone.
    let mut busy = samples_at(&[0, 1, 2], 0.0, 0.0);
    busy[1].decode_tps = Some(12.0);
    assert!(ChartData::build(&busy, SpeedWindow::OneMin).has_data());
    let mut reading = samples_at(&[0, 1, 2], 0.0, 0.0);
    reading[2].prompt_tps = Some(900.0);
    assert!(ChartData::build(&reading, SpeedWindow::OneMin).has_data());
}

#[test]
fn axis_maxima_are_round_numbers_at_or_above_the_data() {
    for (value, expected) in [
        (292.0, 300.0),
        (309.0, 400.0),
        (295.0, 300.0),
        (200.0, 200.0),
        (201.0, 250.0),
        (250.0, 250.0),
        (251.0, 300.0),
        (7_548.0, 8_000.0),
        (8_001.0, 10_000.0),
        (10_000.0, 10_000.0),
        (1.0, 1.0),
        (0.4, 0.4),
        (72.0, 80.0),
        (45.0, 50.0),
        (1_100.0, 1_500.0),
    ] {
        close(nice_ceiling(value), expected);
    }
    close(nice_ceiling(0.0), 1.0);
    close(nice_ceiling(-5.0), 1.0);
    close(nice_ceiling(f64::NAN), 1.0);
}

#[test]
fn the_axis_ladder_is_one_one_and_a_half_two_two_and_a_half_three_four_five_six_eight() {
    // Every step of a decade (100 to 1,000), each the smallest above the one before.
    let mut ladder = Vec::new();
    let mut value = 100.0;
    while value < 1_000.0 {
        let step = nice_ceiling(value);
        ladder.push(step);
        value = step + 0.01;
    }
    assert_eq!(
        ladder,
        [
            100.0, 150.0, 200.0, 250.0, 300.0, 400.0, 500.0, 600.0, 800.0, 1_000.0
        ]
    );
    // No step is more than half as large again as the one before it, so no peak leaves more
    // than a third of its axis empty, at any magnitude.
    let mut peak = 0.003;
    while peak < 5_000_000.0 {
        let axis = nice_ceiling(peak);
        assert!(
            axis >= peak * (1.0 - 1e-9),
            "{peak} is above its axis {axis}"
        );
        assert!(
            axis <= peak * 1.5 * (1.0 + 1e-9),
            "{peak} leaves {axis} mostly empty"
        );
        peak *= 1.007;
    }
}

#[test]
fn the_charts_window_picks_the_latest_samples_of_a_long_history() {
    let mut history = SpeedHistory::default();
    for second in 0..900 {
        history.push(sample(1_000_000 + second * 1_000, 100.0), None);
    }
    let ten = ChartData::build(history.samples(), SpeedWindow::TenMin);
    assert_eq!(ten.samples, 600);
    let one = ChartData::build(history.samples(), SpeedWindow::OneMin);
    assert_eq!(one.samples, 60);
}

// ---- the axes hold ----------------------------------------------------------------------------

#[test]
fn an_axis_holds_while_the_data_moves_a_little_and_follows_when_it_leaves_the_range() {
    // Nothing held: the round number above the peak.
    close(held_axis(Some(190.0), None), 200.0);
    // Held at 250: a peak anywhere from 60 % of it up to it keeps it.
    for peak in [150.0, 170.0, 199.0, 200.0, 249.0, 250.0] {
        close(held_axis(Some(peak), Some(250.0)), 250.0);
    }
    // Above it the axis rises at once, below 60 % it comes down.
    close(held_axis(Some(251.0), Some(250.0)), 300.0);
    close(held_axis(Some(149.0), Some(250.0)), 150.0);
    // Nothing above zero keeps what was, or a unit axis.
    close(held_axis(Some(0.0), Some(250.0)), 250.0);
    close(held_axis(None, None), 1.0);
}

#[test]
fn rebuilding_with_a_little_more_or_less_data_keeps_the_axes() {
    let mut samples = samples_at(&(0..60).collect::<Vec<u64>>(), 190.0, 3_100.0);
    let first = ChartData::build(&samples, SpeedWindow::OneMin);
    close(first.decode_max, 200.0);
    close(first.prompt_max, 4_000.0);
    // The peaks wander between 60 % and 100 % of the held axes: nothing moves.
    let mut held = first.clone();
    for (decode, prompt) in [(130.0, 2_900.0), (199.0, 3_950.0), (125.0, 2_450.0)] {
        for sample in &mut samples {
            sample.decode_tps = Some(decode);
            sample.prompt_tps = Some(prompt);
        }
        held = ChartData::build_held(&samples, SpeedWindow::OneMin, Some(&held));
        close(held.decode_max, 200.0);
        close(held.prompt_max, 4_000.0);
    }
    // A peak beyond the axis raises it; a window that has fallen to a third of it lowers it.
    samples[10].decode_tps = Some(260.0);
    held = ChartData::build_held(&samples, SpeedWindow::OneMin, Some(&held));
    close(held.decode_max, 300.0);
    for sample in &mut samples {
        sample.decode_tps = Some(100.0);
    }
    held = ChartData::build_held(&samples, SpeedWindow::OneMin, Some(&held));
    close(held.decode_max, 100.0);
    // Another window or an emptied history starts fresh.
    let ten = ChartData::build_held(&samples, SpeedWindow::TenMin, Some(&first));
    close(ten.decode_max, 100.0);
    let empty = ChartData::build_held(&[], SpeedWindow::OneMin, Some(&first));
    close(empty.decode_max, 1.0);
}

#[test]
fn the_power_axis_is_round_and_held_the_same_way() {
    let at_watts = |watts: f64| -> Vec<Sample> {
        (0..120_u64)
            .map(|second| Sample {
                power_w: Some(watts),
                ..sample(1_000_000 + second * 1_000, 100.0)
            })
            .collect()
    };
    // 487 W reads a 500 axis, not 487.
    let first = ChartData::build(&at_watts(487.0), SpeedWindow::OneMin);
    assert_eq!(first.power_peak, Some(487.0));
    close(first.power_max, 500.0);
    // A peak that stays inside the held axis keeps it: 320..500 does not breathe.
    for watts in [490.0, 420.0, 320.0] {
        let held = ChartData::build_held(&at_watts(watts), SpeedWindow::OneMin, Some(&first));
        close(held.power_max, 500.0);
    }
    // One that leaves it moves it, up at once and down once it is well below.
    let up = ChartData::build_held(&at_watts(520.0), SpeedWindow::OneMin, Some(&first));
    close(up.power_max, 600.0);
    let down = ChartData::build_held(&at_watts(200.0), SpeedWindow::OneMin, Some(&first));
    close(down.power_max, 200.0);
    // No reading at all keeps what it had, and starts at 1.
    let none = ChartData::build_held(&at_watts(0.0), SpeedWindow::OneMin, Some(&first));
    close(none.power_max, 500.0);
    close(ChartData::build(&[], SpeedWindow::OneMin).power_max, 1.0);
}

#[test]
fn the_hour_axis_is_held_the_same_way() {
    // Ten minutes of 150 tok/s inside an hour of nothing: per-minute means of 150.
    let samples: Vec<Sample> = (0..3_600)
        .map(|second| {
            sample(
                1_000_000 + second * 1_000,
                if second > 2_000 { 150.0 } else { 0.0 },
            )
        })
        .collect();
    let chart = ChartData::build(&samples, SpeedWindow::TenMin);
    assert_eq!(chart.hour_peak, Some(150.0));
    close(chart.hour_max, 150.0);
    let idle: Vec<Sample> = (0..3_600)
        .map(|second| sample(1_000_000 + second * 1_000, 0.0))
        .collect();
    assert_eq!(ChartData::build(&idle, SpeedWindow::TenMin).hour_peak, None);
}

// ---- absolute buckets -------------------------------------------------------------------------

#[test]
fn the_grid_has_one_bucket_per_dot_column_and_never_one_shorter_than_asked() {
    // Ten minutes over 160 dot columns: 3.75 s buckets, one column each, exactly the window.
    assert_eq!(
        grid(600_000, 160, 1_000),
        Grid {
            bucket_ms: 3_750,
            buckets: 160,
            per: 1
        }
    );
    // A minute over 160 columns would be buckets under a sample: seconds, two columns each.
    assert_eq!(
        grid(60_000, 160, 1_000),
        Grid {
            bucket_ms: 1_000,
            buckets: 60,
            per: 2
        }
    );
    // The hour per minute.
    assert_eq!(
        grid(3_600_000, 216, 60_000),
        Grid {
            bucket_ms: 60_000,
            buckets: 60,
            per: 3
        }
    );
    // A plot narrower than the buckets it wants: fewer, longer ones.
    let narrow = grid(3_600_000, 40, 60_000);
    assert!(narrow.buckets <= 40 && narrow.per == 1, "{narrow:?}");
    assert!(narrow.bucket_ms * narrow.buckets as u64 >= 3_600_000 - narrow.bucket_ms);
}

fn decode_of(sample: &Sample) -> Option<f64> {
    sample.decode_tps
}

/// A burst of one sample a second whose decode rate is a function of the absolute second.
fn run_of(from: u64, to: u64) -> Vec<Sample> {
    (from..to)
        .map(|second| sample(second * 1_000 + 137, 50.0 + (second * 37 % 200) as f64))
        .collect()
}

#[test]
fn a_finished_bucket_never_changes_and_the_chart_only_moves_by_whole_buckets() {
    let grid = grid(600_000, 160, 1_000);
    let samples = run_of(10_000, 10_900);
    let at = |end: usize| bucketed(&samples[..end], decode_of, Agg::Max, grid);
    // "Now" advancing one second at a time: the buckets that have closed keep their values.
    for end in 700..899 {
        let (before, after) = (at(end), at(end + 1));
        let slid = after[..grid.buckets - 1] != before[1..];
        let same_bucket =
            samples[end].t_ms / grid.bucket_ms == samples[end - 1].t_ms / grid.bucket_ms;
        if same_bucket {
            // Still filling the newest bucket: everything but it is identical.
            assert_eq!(
                after[..grid.buckets - 1],
                before[..grid.buckets - 1],
                "at {end}"
            );
        } else {
            // A new bucket opened: the old ones moved left by exactly one.
            assert!(!slid, "at {end}");
        }
    }
}

#[test]
fn k_buckets_later_every_finished_bucket_is_k_places_left_and_otherwise_the_same() {
    let grid = grid(600_000, 160, 1_000);
    let samples = run_of(10_000, 10_900);
    let a = bucketed(&samples[..700], decode_of, Agg::Max, grid);
    // Whole buckets later: stop at the first sample of a later bucket.
    let last = samples[699].t_ms / grid.bucket_ms;
    for k in 1..=12_u64 {
        let end = samples
            .iter()
            .position(|sample| sample.t_ms / grid.bucket_ms >= last + k)
            .unwrap();
        let b = bucketed(&samples[..=end], decode_of, Agg::Max, grid);
        let moved = crate::units::saturating_usize(samples[end].t_ms / grid.bucket_ms - last);
        // a's finished buckets are a[..159] (the newest was still filling).
        assert_eq!(
            b[..grid.buckets - moved - 1],
            a[moved..grid.buckets - 1],
            "k = {k}"
        );
    }
}

#[test]
fn a_bucket_without_a_known_value_is_empty_and_a_known_zero_is_not() {
    let grid = grid(60_000, 120, 1_000);
    let mut samples = samples_at(&[0, 1, 2, 6], 0.0, 0.0);
    samples[1].decode_tps = None;
    let values = bucketed(&samples, decode_of, Agg::Max, grid);
    assert_eq!(values.len(), 60);
    // The newest is second 6; seconds 5, 4 and 3 have no samples (four seconds without a look
    // is a gap, not a skipped poll), 2 is a known zero, 1 unknown, 0 a known zero.
    assert_eq!(values[59], Some(0.0));
    assert_eq!(values[58], None);
    assert_eq!(values[57], None);
    assert_eq!(values[56], None);
    assert_eq!(values[55], Some(0.0));
    assert_eq!(values[54], None);
    assert_eq!(values[53], Some(0.0));
    assert!(values[..53].iter().all(Option::is_none));
}

#[test]
fn a_second_a_slow_poll_skipped_is_not_a_hole_but_a_long_silence_is() {
    let grid = grid(60_000, 120, 1_000);
    // 10.95 s, then 12.02 s: second 11 had no look, the samples are a second apart.
    let drifting = [sample(10_950, 100.0), sample(12_020, 120.0)];
    let values = bucketed(&drifting, decode_of, Agg::Max, grid);
    assert_eq!(values[59], Some(120.0));
    assert_eq!(values[58], Some(100.0), "the earlier sample carries on");
    assert_eq!(values[57], Some(100.0));
    assert!(values[..57].iter().all(Option::is_none));
    // Up to two seconds missing is still the silence of a poll or two.
    let slow = [sample(10_100, 100.0), sample(12_500, 120.0)];
    let values = bucketed(&slow, decode_of, Agg::Max, grid);
    assert_eq!(&values[57..], [Some(100.0), Some(100.0), Some(120.0)]);
    let slower = [sample(10_100, 100.0), sample(14_200, 120.0)];
    let values = bucketed(&slower, decode_of, Agg::Max, grid);
    assert_eq!(
        &values[55..],
        [Some(100.0), None, None, None, Some(120.0)],
        "four seconds without a look is a gap and stays one"
    );
    // A value that was not known is not carried into the gap.
    let mut unknown = [sample(10_950, 100.0), sample(12_020, 120.0)];
    unknown[0].decode_tps = None;
    let values = bucketed(&unknown, decode_of, Agg::Max, grid);
    assert_eq!(values[58], None);
    // Buckets a few seconds long hold both samples: nothing to carry.
    let coarse = Grid {
        bucket_ms: 5_000,
        buckets: 4,
        per: 1,
    };
    let values = bucketed(&drifting, decode_of, Agg::Max, coarse);
    assert_eq!(values, [None, None, None, Some(120.0)]);
}

#[test]
fn a_stall_then_a_replaced_newest_sample_leaves_the_finished_columns_as_they_were() {
    // Samples at 8.9 s and 11.3 s (two seconds without a look between them), then a later look
    // in second 11 that replaces the second one. Whether the stall is filled depends on the
    // seconds the samples are in, which a replacement within its second cannot change.
    let grid = grid(60_000, 120, 1_000);
    let mut history = SpeedHistory::default();
    history.push(sample(8_900, 100.0), None);
    history.push(sample(11_300, 120.0), None);
    let before = bucketed(history.samples(), decode_of, Agg::Max, grid);
    assert_eq!(
        &before[56..],
        [Some(100.0), Some(100.0), Some(100.0), Some(120.0)]
    );
    for t_ms in [11_600, 11_999] {
        history.push(sample(t_ms, 130.0), None);
        let after = bucketed(history.samples(), decode_of, Agg::Max, grid);
        assert_eq!(after.len(), before.len());
        // Every column but the newest is what it was: filled stays filled.
        assert_eq!(after[..59], before[..59], "replaced at {t_ms}");
        assert_eq!(after[59], Some(130.0));
    }
}

#[test]
fn a_poll_that_drifts_leaves_no_holes_and_the_finished_buckets_still_never_change() {
    // The 1 s pace of a ready model: a look every 1.05 s plus jitter, so now and then a second
    // has none.
    let mut history = SpeedHistory::default();
    let mut t_ms = 100_040_u64;
    let mut at = Vec::new();
    for look in 0..300_u64 {
        t_ms += 1_050 + (look * 37 % 90);
        history.push(sample(t_ms, 50.0 + (look * 29 % 200) as f64), None);
        at.push(history.samples().to_vec());
    }
    let grid = grid(60_000, 120, 1_000);
    let latest = bucketed(history.samples(), decode_of, Agg::Max, grid);
    let known: Vec<usize> = (0..latest.len()).filter(|i| latest[*i].is_some()).collect();
    assert_eq!(
        known.len(),
        latest.len(),
        "{latest:?}: no hole in the minute"
    );
    // Every prefix: the buckets that had closed are the same one look later, moved left by the
    // buckets that opened.
    for end in 70..at.len() - 1 {
        let (before, after) = (&at[end], &at[end + 1]);
        let a = bucketed(before, decode_of, Agg::Max, grid);
        let b = bucketed(after, decode_of, Agg::Max, grid);
        let moved = crate::units::saturating_usize(
            after.last().unwrap().t_ms / grid.bucket_ms
                - before.last().unwrap().t_ms / grid.bucket_ms,
        );
        assert_eq!(
            b[..grid.buckets - moved - 1],
            a[moved..grid.buckets - 1],
            "at look {end}"
        );
    }
}

#[test]
fn buckets_take_the_peak_the_mean_or_the_mean_of_the_active_seconds() {
    let grid = Grid {
        bucket_ms: 4_000,
        buckets: 2,
        per: 1,
    };
    let samples: Vec<Sample> = [
        (0, 100.0),
        (1, 0.0),
        (2, 300.0),
        (3, 0.0),
        (4, 40.0),
        (5, 0.0),
    ]
    .iter()
    .map(|(second, rate)| sample(8_000 + second * 1_000, *rate))
    .collect();
    let of = |agg| bucketed(&samples, decode_of, agg, grid);
    assert_eq!(of(Agg::Max), [Some(300.0), Some(40.0)]);
    assert_eq!(of(Agg::Mean), [Some(100.0), Some(20.0)]);
    assert_eq!(of(Agg::MeanActive), [Some(200.0), Some(40.0)]);
    // All zero: the active mean is a zero, not a hole.
    let zeros = samples_at(&[0, 1], 0.0, 0.0);
    assert_eq!(
        bucketed(
            &zeros,
            decode_of,
            Agg::MeanActive,
            Grid {
                bucket_ms: 4_000,
                buckets: 1,
                per: 1
            }
        ),
        [Some(0.0)]
    );
}

// ---- the sparkline ----------------------------------------------------------------------------

/// `count` samples one second apart ending at 100_000 + count s, decode alternating between
/// `high` and zero.
fn spiky(count: u64, high: f64) -> Vec<Sample> {
    (0..count)
        .map(|second| Sample {
            t_ms: 100_000 + second * 1_000,
            decode_tps: Some(if second % 2 == 0 { high } else { 0.0 }),
            prompt_tps: Some(if second % 2 == 0 { 0.0 } else { 6_000.0 }),
            gpu_util: Some(if second % 2 == 0 { 100.0 } else { 0.0 }),
            power_w: None,
        })
        .collect()
}

#[test]
fn the_sparkline_has_a_fixed_number_of_bars_of_the_windows_mean_load() {
    // Ten minutes at alternating 100 and 0: every bar is about half.
    let chart = ChartData::build(&spiky(600, 300.0), SpeedWindow::TenMin);
    assert_eq!(chart.spark.len(), SPARK_BARS);
    assert!(
        chart.spark.iter().all(|bar| matches!(bar, Some(3..=5))),
        "{:?}",
        chart.spark
    );
    // Constant load fills every bar: 8 is the tallest.
    let steady: Vec<Sample> = (0..600)
        .map(|second| Sample {
            gpu_util: Some(100.0),
            ..spiky(600, 1.0)[second]
        })
        .collect();
    let chart = ChartData::build(&steady, SpeedWindow::TenMin);
    assert!(chart.spark.iter().all(|bar| *bar == Some(8)));
    // No load at all is the lowest bar, not a hole.
    let zero: Vec<Sample> = (0..600)
        .map(|second| Sample {
            gpu_util: Some(0.0),
            ..spiky(600, 1.0)[second]
        })
        .collect();
    assert!(
        ChartData::build(&zero, SpeedWindow::TenMin)
            .spark
            .iter()
            .all(|bar| *bar == Some(0))
    );
}

#[test]
fn the_sparkline_keeps_its_finished_bars_while_time_moves_on() {
    // Load that depends on the absolute second: the finished bars stay put until a new one
    // opens, and then they move left by exactly one.
    let load = |second: u64| ((second * 53) % 101) as f64;
    let samples: Vec<Sample> = (0..2_000)
        .map(|second| Sample {
            gpu_util: Some(load(second)),
            ..sample(5_000_000 + second * 1_000, 1.0)
        })
        .collect();
    let bars = |end: usize| ChartData::build(&samples[..end], SpeedWindow::TenMin).spark;
    let bucket_ms = 600_000_u64.div_ceil(SPARK_BARS as u64);
    for end in 1_000..1_100 {
        let (before, after) = (bars(end), bars(end + 1));
        let opened = samples[end].t_ms / bucket_ms != samples[end - 1].t_ms / bucket_ms;
        if opened {
            assert_eq!(
                after[..SPARK_BARS - 2],
                before[1..SPARK_BARS - 1],
                "at {end}"
            );
        } else {
            assert_eq!(
                after[..SPARK_BARS - 1],
                before[..SPARK_BARS - 1],
                "at {end}"
            );
        }
    }
}

#[test]
fn a_history_shorter_than_the_window_fills_the_sparkline_from_the_right() {
    // 60 s in a ten-minute window: only the last bars have samples.
    let chart = ChartData::build(&spiky(60, 300.0), SpeedWindow::TenMin);
    let known = chart.spark.iter().filter(|bar| bar.is_some()).count();
    assert!((3..=5).contains(&known), "{known} bars");
    assert!(
        chart.spark[..SPARK_BARS - known]
            .iter()
            .all(Option::is_none)
    );
    assert!(
        chart.spark[SPARK_BARS - known..]
            .iter()
            .all(Option::is_some)
    );
    // Unknown load is a hole, not zero.
    let unknown: Vec<Sample> = (0..60)
        .map(|second| Sample {
            gpu_util: None,
            ..spiky(60, 1.0)[second]
        })
        .collect();
    assert!(
        ChartData::build(&unknown, SpeedWindow::OneMin)
            .spark
            .iter()
            .all(Option::is_none)
    );
}

// ---- painting finished requests ----------------------------------------------------------------

/// An idle second: the model reports zero, the GPU has readings.
fn idle(t_ms: u64) -> Sample {
    Sample {
        t_ms,
        decode_tps: Some(0.0),
        prompt_tps: Some(0.0),
        gpu_util: Some(5.0),
        power_w: Some(110.0),
    }
}

/// A 7-token answer at 168 tok/s that ended at `ended_ms`: 40 ms of decoding, 100 ms in all.
fn tiny(ended_ms: u64) -> Finished {
    Finished {
        ended_ms,
        duration_ms: 100,
        ttft_ms: Some(60),
        prompt_tokens: 26,
        cached_tokens: 19,
        output_tokens: 7,
        decode_tps: Some(168.0),
    }
}

#[test]
fn a_request_too_short_for_a_live_sample_still_gets_its_bar() {
    let mut history = SpeedHistory::default();
    for t in [10_000, 11_000, 12_000, 13_000] {
        history.push(idle(t), None);
    }
    assert!(!ChartData::build(history.samples(), SpeedWindow::TenMin).has_data());
    assert!(history.paint(&[tiny(11_500)]));
    let chart = ChartData::build(history.samples(), SpeedWindow::TenMin);
    assert!(chart.has_data(), "the request shows");
    assert_eq!(chart.peak_decode, Some(168.0));
    let painted = history.samples()[1];
    assert_eq!((painted.t_ms, painted.decode_tps), (11_000, Some(168.0)));
    // Its prompt (7 fresh tokens in 60 ms) is painted where it was read.
    assert!(
        painted
            .prompt_tps
            .is_some_and(|rate| (rate - 116.67).abs() < 0.1)
    );
    // The GPU readings of that second are the live ones, untouched.
    assert_eq!(painted.power_w, Some(110.0));
}

#[test]
fn painting_is_done_once_and_only_raises() {
    let mut history = SpeedHistory::default();
    for t in [10_000, 11_000, 12_000] {
        let busy = Sample {
            decode_tps: Some(200.0),
            prompt_tps: Some(500.0),
            ..idle(t)
        };
        history.push(busy, None);
    }
    let before = history.samples().to_vec();
    // A slower request over seconds that already read faster changes nothing.
    assert!(!history.paint(&[tiny(11_500)]));
    assert_eq!(history.samples(), before.as_slice());
    // The same record again (every snapshot carries it) is skipped.
    history.push(idle(13_000), None);
    let mut faster = tiny(12_500);
    faster.decode_tps = Some(300.0);
    assert!(history.paint(&[faster]));
    let after = history.samples().to_vec();
    assert!(!history.paint(&[faster, tiny(11_500)]));
    assert_eq!(history.samples(), after.as_slice());
}

#[test]
fn a_request_in_the_newest_second_waits_for_the_next_one() {
    let mut history = SpeedHistory::default();
    history.push(idle(10_000), None);
    history.push(idle(11_000), None);
    // Ended within the newest second: that sample is still replaced by each look.
    assert!(!history.paint(&[tiny(11_400)]));
    history.push(idle(11_800), None);
    assert_eq!(
        history.samples()[1].decode_tps,
        Some(0.0),
        "the later look won"
    );
    history.push(idle(12_000), None);
    assert!(history.paint(&[tiny(11_400)]));
    assert_eq!(history.samples()[1].decode_tps, Some(168.0));
}

#[test]
fn a_painted_second_without_a_sample_keeps_the_gpu_charts_bridged() {
    let mut history = SpeedHistory::default();
    // The poll skipped second 11.
    history.push(idle(10_000), None);
    history.push(idle(12_000), None);
    history.push(idle(13_000), None);
    assert!(history.paint(&[tiny(11_500)]));
    let added = history.samples()[1];
    assert_eq!(added.t_ms, 11_000);
    assert_eq!(added.decode_tps, Some(168.0));
    assert_eq!(added.power_w, Some(110.0), "from the second before");
    let grid = Grid {
        bucket_ms: 1_000,
        buckets: 4,
        per: 1,
    };
    let power = bucketed(history.samples(), |sample| sample.power_w, Agg::Mean, grid);
    assert!(power.iter().all(Option::is_some), "no hole: {power:?}");
}

#[test]
fn painting_reaches_back_within_the_held_hour_only() {
    let mut history = SpeedHistory::default();
    history.push(idle(4_000_000), None);
    history.push(idle(4_001_000), None);
    // Ended more than an hour before the newest sample: out of the chart.
    assert!(!history.paint(&[tiny(300_000)]));
    assert_eq!(history.samples().len(), 2);
    // Ended a minute before the TUI's first sample: painted, in order.
    assert!(history.paint(&[tiny(3_940_500)]));
    let times: Vec<u64> = history.samples().iter().map(|sample| sample.t_ms).collect();
    assert_eq!(times, [3_940_000, 4_000_000, 4_001_000]);
    assert_eq!(history.samples()[0].decode_tps, Some(168.0));
    assert_eq!(
        history.samples()[0].power_w,
        None,
        "nothing before it to carry"
    );
}

#[test]
fn a_seed_after_painting_keeps_the_seconds_gpu_readings() {
    let mut history = SpeedHistory::default();
    let live = |t_ms| Sample {
        power_w: None,
        gpu_util: None,
        ..idle(t_ms)
    };
    history.push(live(NOW_MS - 2_000), None);
    history.push(live(NOW_MS), None);
    let ended = NOW_MS - 1_500;
    assert!(history.paint(&[tiny(ended)]));
    // The daemon's history arrives afterwards and covers that second with GPU readings.
    let seeded = json!({
        "generation": 3,
        "interval_ms": 1_000,
        "samples": [{"t_ms": ended, "decode_tps": 0.0, "prompt_tps": 0.0,
                     "gpu_util": 88.0, "power_w": 420.0}],
    });
    assert!(history.seed(&seeded.to_string(), Some(3)));
    let painted = history
        .samples()
        .iter()
        .find(|sample| sample.t_ms / 1_000 == ended / 1_000)
        .copied()
        .expect("the painted second");
    assert_eq!(painted.decode_tps, Some(168.0), "the paint stays");
    assert_eq!(
        (painted.gpu_util, painted.power_w),
        (Some(88.0), Some(420.0))
    );
}
