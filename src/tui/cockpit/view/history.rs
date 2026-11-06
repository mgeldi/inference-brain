//! HOUR and the GPU history: the bar charts a tall side-by-side screen has room for.
//!
//! HOUR is the last 60 minutes, a bar a minute: the mean decode rate over the seconds the model
//! was decoding. POWER and UTIL are the board's power and load over the SPEED window. All three
//! are drawn like SPEED's bars, from absolute time buckets (see `speed_history`), so a finished
//! bucket never changes and the picture only moves left; their right edge is "now" like
//! SPEED's.

use super::speed::{LEFT_GUTTER, RIGHT_GUTTER, label, left_axis};
use super::{At, INDENT, fit_words, heading, pair_of, put, put_sides, right_edge, text};
use crate::tui::cockpit::derive;
use crate::tui::cockpit::plot::BarPlot;
use crate::tui::cockpit::speed_history::{
    Agg, ChartData, Grid, HOUR_BUCKET_MS, HOUR_MS, SECOND_MS, Sample, bucketed, grid,
};
use crate::tui::cockpit::state::Cockpit;
use crate::tui::cockpit::theme::{Family, Mode, Theme};
use crate::units::f64_to_usize_saturating;
use ratatui::buffer::Buffer;
use ratatui::layout::Rect;

/// HOUR: a heading, the bars and a row of time labels.
pub(super) fn render_hour(buffer: &mut Buffer, area: Rect, cockpit: &Cockpit) {
    if area.height < 3 || area.width < 20 {
        return;
    }
    let (theme, chart) = (&cockpit.theme, &cockpit.chart);
    let (x0, x1) = (area.x + INDENT, right_edge(area));
    let mut left = vec![
        heading(theme, "HOUR"),
        text(90, "  ", "last 60 min", theme.label),
        text(80, "  ", "decode per minute", theme.label),
    ];
    if let Some(peak) = chart.hour_peak {
        left.push(pair_of(
            60,
            "  ",
            "peak",
            theme,
            (Family::Speed, &format!("{} tok/s", derive::rate(peak))),
        ));
    }
    put_sides(buffer, area.y, (x0, x1), (left, Vec::new()), theme.label);

    // The bars end where SPEED's do, so the two "now" edges line up.
    let rows = Rect::new(area.x, area.y + 1, area.width, area.height - 2);
    let right_gutter = if chart.peak_prompt.is_some() {
        RIGHT_GUTTER
    } else {
        0
    };
    let (plot_x, plot_right) = (x0 + LEFT_GUTTER, x1.saturating_sub(right_gutter));
    if plot_right <= plot_x {
        return;
    }
    let plot = Rect::new(plot_x, rows.y, plot_right - plot_x, rows.height);
    let mut bars = BarPlot::new(plot.width, plot.height);
    let grid = grid(HOUR_MS, bars.columns(), HOUR_BUCKET_MS);
    let minutes = bucketed(
        cockpit.speed.samples(),
        |sample| sample.decode_tps,
        Agg::MeanActive,
        grid,
    );
    bars.bars_of(grid, &minutes, chart.hour_max);
    bars.render(
        buffer,
        (plot.x, plot.y),
        (theme.accent, theme.label, theme.label),
        theme.mode == Mode::Mono,
    );
    left_axis(buffer, rows, plot, (chart.hour_max, true), theme);

    hour_labels(buffer, area.bottom() - 1, plot, grid, theme);
}

/// The time labels under HOUR's bars on row `y`: the oldest bar's age, half of it and now.
fn hour_labels(buffer: &mut Buffer, y: u16, plot: Rect, grid: Grid, theme: &Theme) {
    let span = plot.width;
    let start = plot.x;
    let age = grid.buckets as u64 * grid.bucket_ms / HOUR_BUCKET_MS;
    let oldest = format!("-{age} m");
    let half = format!("-{} m", age / 2);
    let now_x = plot.right().saturating_sub(3);
    let half_x = start + span / 2 - 2;
    let mut at = |x: u16, words: &str| {
        let shown = fit_words(words, usize::from(plot.right().saturating_sub(x)));
        put(
            buffer,
            At {
                x,
                y,
                right: plot.right(),
            },
            &shown,
            theme.label,
        );
    };
    at(start, &oldest);
    at(now_x, "now");
    // The middle one only when it clears both ends.
    if half_x > start + 6 && half_x + 6 < now_x {
        at(half_x, &half);
    }
}

/// The POWER axis never ends below this many watts, so a board idling at a few watts is not
/// drawn as full bars.
const MIN_POWER_AXIS: f64 = 100.0;

/// What a GPU history chart shows.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Reading {
    Power,
    Load,
}

/// How a sample gives the reading a chart draws.
type Pick = fn(&Sample) -> Option<f64>;

/// The series a GPU history chart draws: its heading, how a sample gives it, and the axis end.
fn gpu_series(reading: Reading, chart: &ChartData) -> (&'static str, Pick, f64) {
    match reading {
        // A round axis end over the data, held while the peak moves inside it, so an idle
        // board's 110 W is a bar and not a dot under a 500 W line. The limit's line is drawn
        // when it lies on the axis; the heading quotes it either way.
        Reading::Power => (
            "POWER",
            |sample| sample.power_w,
            chart.power_max.max(MIN_POWER_AXIS),
        ),
        Reading::Load => ("UTIL", |sample| sample.gpu_util, 100.0),
    }
}

/// POWER or UTIL: a heading and the bars of the board's mean reading per bucket over the SPEED
/// window. POWER has the power limit as a dotted line and its axis reaches at least it, rounded
/// and held like the other charts.
pub(super) fn render_gpu(buffer: &mut Buffer, area: Rect, cockpit: &Cockpit, reading: Reading) {
    if area.height < 2 || area.width < 20 {
        return;
    }
    let (theme, chart) = (&cockpit.theme, &cockpit.chart);
    let (x0, x1) = (area.x + INDENT, right_edge(area));
    let limit = cockpit
        .vm
        .gpu
        .as_ref()
        .and_then(|gpu| gpu.power_limit_w)
        .filter(|limit| *limit > 0.0 && reading == Reading::Power);
    let (name, pick, max) = gpu_series(reading, chart);
    let mut left = vec![
        heading(theme, name),
        text(90, "  ", cockpit.window.label(), theme.label),
    ];
    if let Some(limit) = limit {
        left.push(pair_of(
            60,
            "  ",
            "limit",
            theme,
            (Family::Gpu, &format!("{} W", derive::rate(limit))),
        ));
    }
    put_sides(buffer, area.y, (x0, x1), (left, Vec::new()), theme.label);

    let rows = Rect::new(area.x, area.y + 1, area.width, area.height - 1);
    let plot_x = x0 + LEFT_GUTTER;
    if x1 <= plot_x {
        return;
    }
    let plot = Rect::new(plot_x, rows.y, x1 - plot_x, rows.height);
    let mut bars = BarPlot::new(plot.width, plot.height);
    let grid = grid(cockpit.window.millis(), bars.columns(), SECOND_MS);
    let values = bucketed(cockpit.speed.samples(), pick, Agg::Mean, grid);
    if values.iter().all(Option::is_none) {
        label(buffer, rows.y, (plot.x, x1), "no readings", theme.label);
        return;
    }
    bars.bars_of(grid, &values, max);
    if let Some(limit) = limit.filter(|limit| *limit <= max) {
        let top = bars.eighths() - 1;
        bars.line(f64_to_usize_saturating(
            ((limit / max).clamp(0.0, 1.0) * top as f64).round(),
        ));
    }
    bars.render(
        buffer,
        (plot.x, plot.y),
        (theme.accent, theme.label, theme.label),
        theme.mode == Mode::Mono,
    );
    left_axis(buffer, rows, plot, (max, true), theme);
}
