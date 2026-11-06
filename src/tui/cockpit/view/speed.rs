//! SPEED: a bar chart of decode (solid bars, on the left axis) and prompt speed (a stroke line, on the right
//! one) over the chosen window, and the busy split of the last hour under it.
//!
//! The bars are drawn from the held samples in absolute time buckets (see `speed_history`),
//! so the history never changes shape, it only moves left; the axes' ends come prepared from
//! `Cockpit::chart` and are held until the data leaves them. The two axes are drawn by hand:
//! each series is scaled to its own, so the labels are just the round maxima.

use super::{
    At, INDENT, Segment, gateway, heading, pair_of, put, put_sides, right_edge, text, width_of,
};
use crate::tui::cockpit::derive;
use crate::tui::cockpit::model::Window1h;
use crate::tui::cockpit::plot::BarPlot;
use crate::tui::cockpit::speed_history::{Agg, SECOND_MS, bucketed, grid};
use crate::tui::cockpit::state::Cockpit;
use crate::tui::cockpit::theme::{Family, Mode, Theme};
use crate::tui::cockpit::widgets::StackedBar;
use crate::units::saturating_u16_from_usize;
use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style};
use ratatui::widgets::Widget;

/// Columns of the decode axis: a right-aligned label of up to four, a space and the tick.
pub(super) const LEFT_GUTTER: u16 = 6;
/// Columns of the prompt axis: the tick, a space and a label of up to five.
pub(super) const RIGHT_GUTTER: u16 = 7;
/// The last-hour bar's label, and how wide the bar may be.
const HOUR_LABEL: u16 = 11;
const HOUR_BAR: (u16, u16) = (8, 40);

pub(super) fn render(buffer: &mut Buffer, area: Rect, cockpit: &Cockpit) {
    if area.is_empty() || area.width < 20 {
        return;
    }
    let theme = &cockpit.theme;
    let chart = &cockpit.chart;
    let x0 = area.x + INDENT;
    let x1 = right_edge(area);

    // Heading: the window and the peak on the left, the legend on the right.
    let mut left = vec![
        heading(theme, "SPEED"),
        text(90, "  ", cockpit.window.label(), theme.label),
    ];
    if let Some(peak) = chart.peak_decode.filter(|peak| *peak > 0.0) {
        left.push(pair_of(
            60,
            "  ",
            "peak",
            theme,
            (Family::Speed, &format!("{} tok/s", derive::rate(peak))),
        ));
    }
    // A panel that carries the port's words in place of a chart draws no series, so it has no
    // legend for one (P2).
    let right = if chart.has_data() || !gateway::speaks(cockpit) {
        legend(theme)
    } else {
        Vec::new()
    };
    put_sides(buffer, area.y, (x0, x1), (left, right), theme.label);

    // The last hour's split takes the last row when there is one and the section is tall
    // enough for a graph row besides.
    let hour = cockpit.vm.window_1h.as_ref().filter(|_| area.height >= 3);
    let graph_rows = area.height - 1 - u16::from(hour.is_some());
    if graph_rows > 0 {
        graph(
            buffer,
            Rect::new(area.x, area.y + 1, area.width, graph_rows),
            cockpit,
        );
    }
    if let Some(hour) = hour {
        last_hour(buffer, area.bottom() - 1, area, hour, theme);
    }
}

/// The legend draws each series the way the chart does: a solid bar, a bold stroke.
fn legend(theme: &Theme) -> Vec<Segment> {
    vec![
        Segment::parts(
            50,
            "   ",
            vec![
                ("█".to_string(), theme.accent),
                (" decode".to_string(), theme.label),
            ],
        ),
        Segment::parts(
            50,
            "   ",
            vec![
                (
                    "──".to_string(),
                    theme.prompt_line.add_modifier(Modifier::BOLD),
                ),
                (" prompt".to_string(), theme.label),
            ],
        ),
    ]
}

fn graph(buffer: &mut Buffer, area: Rect, cockpit: &Cockpit) {
    let (theme, chart) = (&cockpit.theme, &cockpit.chart);
    let x0 = area.x + INDENT;
    let x1 = right_edge(area);
    let with_prompt = chart.peak_prompt.is_some();
    // The panel's axes scale a rate the engine reported. When the panel's rows carry the port's
    // words instead — the gateway-only case, where the engine gave the cockpit no rate to draw —
    // there is no tok/s to measure, so the axes stay away and the words take the panel's whole
    // width (U2): a scale of 0 / 0.5 / 1.0 over an empty graph reads as a chart of zeros, which
    // is a claim nobody made. An idle engine that did report its rates keeps its axes.
    let words = (!chart.has_data())
        .then(|| gateway::chart_message(cockpit, usize::from(x1 - x0), usize::from(area.height)))
        .flatten();
    let scaled = words.is_none();
    let plot_x = if scaled { x0 + LEFT_GUTTER } else { x0 };
    let plot_right = if scaled && with_prompt {
        x1.saturating_sub(RIGHT_GUTTER)
    } else {
        x1
    };
    if plot_right <= plot_x {
        return;
    }
    let plot = Rect::new(plot_x, area.y, plot_right - plot_x, area.height);

    // Decode is a solid bar per time bucket in the accent colour; prompt is a bold stroke per
    // bucket on the right axis, in its own colour, drawn over the bars (with the bar's colour
    // behind it where it crosses one), so neither hides the other.
    let mut bars = BarPlot::new(plot.width, plot.height);
    if scaled {
        let grid = grid(cockpit.window.millis(), bars.columns(), SECOND_MS);
        let samples = cockpit.speed.samples();
        let decode = bucketed(samples, |sample| sample.decode_tps, Agg::Max, grid);
        bars.bars_of(grid, &decode, chart.decode_max);
        if with_prompt {
            let prompt = bucketed(samples, |sample| sample.prompt_tps, Agg::Max, grid);
            bars.marks_of(grid, &prompt, chart.prompt_max);
        }
    }
    if !chart.has_data() {
        bars.line(0);
    }
    bars.render(
        buffer,
        (plot.x, plot.y),
        (theme.accent, theme.prompt_line, theme.label),
        theme.mode == Mode::Mono,
    );

    if scaled {
        axes(buffer, area, plot, with_prompt, cockpit);
    }
    if !chart.has_data() {
        note(buffer, plot, cockpit, theme, words);
    }
}

/// The panel's words when it has no rate to draw: the port's counts and the engine's declared
/// reason, in the rows the panel has, centred in it.
fn note(
    buffer: &mut Buffer,
    plot: Rect,
    cockpit: &Cockpit,
    theme: &Theme,
    words: Option<Vec<String>>,
) {
    let chart = &cockpit.chart;
    let lines = words
        .or_else(|| {
            gateway::chart_message(cockpit, usize::from(plot.width), usize::from(plot.height))
        })
        .unwrap_or_else(|| {
            vec![if chart.samples == 0 {
                "no samples yet".to_string()
            } else {
                format!("no requests in the {}", cockpit.window.label())
            }]
        });
    let rows = lines.len().min(usize::from(plot.height));
    let top = plot.y + (plot.height - saturating_u16_from_usize(rows)) / 2;
    for (index, line) in lines.iter().take(rows).enumerate() {
        let x = plot.x
            + plot
                .width
                .saturating_sub(saturating_u16_from_usize(width_of(line)))
                / 2;
        label(
            buffer,
            top + saturating_u16_from_usize(index),
            (x, plot.right()),
            line,
            theme.label,
        );
    }
}

/// The two axes' labels and ticks.
fn axes(buffer: &mut Buffer, area: Rect, plot: Rect, with_prompt: bool, cockpit: &Cockpit) {
    let (theme, chart) = (&cockpit.theme, &cockpit.chart);
    // Keep the full axes while idle; during a request, an inactive series labels only zero.
    let scaled = |peak: Option<f64>| !chart.has_data() || peak.is_some_and(|peak| peak > 0.0);
    let (decode_scaled, prompt_scaled) = (scaled(chart.peak_decode), scaled(chart.peak_prompt));
    left_axis(buffer, area, plot, (chart.decode_max, decode_scaled), theme);
    if !with_prompt {
        return;
    }
    let last = area.height - 1;
    for (row, share) in tick_rows(area.height) {
        let y = area.y + row;
        let tick = if row == last && last > 0 {
            "┼"
        } else {
            "├"
        };
        put(
            buffer,
            At {
                x: plot.right(),
                y,
                right: plot.right() + 1,
            },
            tick,
            theme.prompt_line,
        );
        if prompt_scaled || share == 0.0 {
            let text = derive::rate(chart.prompt_max * share);
            label(
                buffer,
                y,
                (plot.right() + 2, right_edge(area)),
                &text,
                theme.prompt_line,
            );
        }
    }
}

/// The rows of an axis `height` rows tall that carry a tick, with their share of the maximum:
/// the maximum, half of it in the middle and zero at the bottom; a single row has room for the
/// maximum only.
pub(super) fn tick_rows(height: u16) -> Vec<(u16, f64)> {
    let last = height.saturating_sub(1);
    match height {
        0 => Vec::new(),
        1 => vec![(0, 1.0)],
        2 => vec![(0, 1.0), (1, 0.0)],
        _ => vec![(0, 1.0), (last / 2, 0.5), (last, 0.0)],
    }
}

/// The axis at the left of `plot`: ticks next to it and their values (`max` times the tick's
/// share) before them, right-aligned, a space short of the tick. An axis that is not `scaled`
/// labels only its zero.
pub(super) fn left_axis(
    buffer: &mut Buffer,
    area: Rect,
    plot: Rect,
    (max, scaled): (f64, bool),
    theme: &Theme,
) {
    let last = area.height.saturating_sub(1);
    for (row, share) in tick_rows(area.height) {
        let y = area.y + row;
        let tick = if row == last && last > 0 {
            "┼"
        } else {
            "┤"
        };
        if scaled || share == 0.0 {
            let text = derive::rate(max * share);
            let x = (plot.x - 2).saturating_sub(saturating_u16_from_usize(width_of(&text)));
            label(buffer, y, (x, plot.x - 2), &text, theme.label);
        }
        put(
            buffer,
            At {
                x: plot.x - 1,
                y,
                right: plot.x,
            },
            tick,
            theme.label,
        );
    }
}

/// A whole label in `columns`, or none of it.
pub(super) fn label(buffer: &mut Buffer, y: u16, columns: (u16, u16), words: &str, style: Style) {
    put_sides(
        buffer,
        y,
        columns,
        (vec![text(100, "", words, style)], Vec::new()),
        style,
    );
}

fn last_hour(buffer: &mut Buffer, y: u16, area: Rect, hour: &Window1h, theme: &Theme) {
    let x0 = area.x + INDENT;
    put(
        buffer,
        At {
            x: x0,
            y,
            right: area.right(),
        },
        "busy (1 h)",
        theme.label,
    );
    let bar_x = x0 + HOUR_LABEL;
    let bar_width = (area.width / 3)
        .clamp(HOUR_BAR.0, HOUR_BAR.1)
        .min(area.right().saturating_sub(bar_x));
    let share = |part: Option<f64>| part.unwrap_or(0.0);
    let parts = [
        (share(hour.decode_pct), '█', theme.accent),
        (share(hour.prefill_pct), '▓', theme.prompt_line),
        (share(hour.idle_pct), '░', theme.track),
    ];
    StackedBar { parts: &parts }.render(Rect::new(bar_x, y, bar_width, 1), buffer);

    let mut split = Vec::new();
    for (priority, label, part) in [
        (90, "decode", hour.decode_pct),
        (70, "prefill", hour.prefill_pct),
        (50, "idle", hour.idle_pct),
    ] {
        if let Some(pct) = part {
            split.push(text(
                priority,
                if split.is_empty() { "" } else { " · " },
                format!("{label} {pct:.0} %"),
                theme.label,
            ));
        }
    }
    put_sides(
        buffer,
        y,
        (bar_x + bar_width + 2, right_edge(area)),
        (split, Vec::new()),
        theme.label,
    );
}
