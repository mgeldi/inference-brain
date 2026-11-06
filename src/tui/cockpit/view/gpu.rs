//! GPU: the VRAM gauge with what holds it, the power gauge with the cap chip, temperature
//! and clocks, and the load sparkline with the energy per token.
//!
//! Where the section is wide enough each row carries its details at its right: the holders on
//! the VRAM row, the clocks on the POWER row, the energy per token on the UTIL row. In a
//! narrower one the details move under the gauges, on rows the layout is asked for, and each
//! group says what it is (`held by`, `clocks`), since holders and clocks must never share an
//! unlabeled line. Whole details are dropped, least important first, when even that is short.

use super::{
    At, INDENT, Segment, heading, measured, natural_width, priority_below, put, put_sides,
    right_edge, text,
};
use crate::tui::cockpit::derive::{self, Gauge};
use crate::tui::cockpit::model::{GpuView, Phase};
use crate::tui::cockpit::state::Cockpit;
use crate::tui::cockpit::theme::{Family, Theme};
use crate::tui::cockpit::widgets::Gauge8;
use crate::units::{f64_to_usize_saturating, saturating_u16_from_usize};
use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style};
use ratatui::widgets::Widget;

/// Row labels sit after the heading; the bars after the labels.
const LABEL_X: u16 = INDENT + 5;
const GAUGE_X: u16 = LABEL_X + 6;
const MIN_GAUGE: u16 = 8;
const MAX_GAUGE: u16 = 26;
/// The columns between a row's values and its details, when they share the row.
const DETAILS_GAP: u16 = 3;
/// From this terminal height the wrapped details get a row per group.
const TALL_HEIGHT: u16 = 32;
/// The load sparkline's bars, from nothing to a full cell.
const BARS: [char; 9] = ['▁', '▁', '▂', '▃', '▄', '▅', '▆', '▇', '█'];

/// What sits in the bar's place.
enum Bar {
    Gauge {
        ratio: f64,
        fill: Style,
    },
    /// The load history: `ChartData::spark` resampled to the gauge's width.
    Sparkline,
    None,
}

struct GpuRow {
    label: &'static str,
    bar: Bar,
    value: Vec<Segment>,
    details: Vec<Segment>,
}

/// How many rows the section would like in `width` columns of a terminal `height` rows tall:
/// three, or one or two more for details that do not fit beside their gauges.
pub(super) fn wanted_rows(cockpit: &Cockpit, width: u16, height: u16) -> u16 {
    let Some(gpu) = &cockpit.vm.gpu else {
        return 3;
    };
    let rows = rows(cockpit, gpu);
    if fits_inline(&rows, width) {
        return 3;
    }
    let holders = !rows[0].details.is_empty();
    let others = !rows[1].details.is_empty() || !rows[2].details.is_empty();
    match (holders, others) {
        (false, false) => 3,
        (true, true) if height >= TALL_HEIGHT => 5,
        _ => 4,
    }
}

/// Whether every row's values and details fit in `width` columns beside a gauge of at least
/// the least width.
fn fits_inline(rows: &[GpuRow], width: u16) -> bool {
    let room = usize::from(width.saturating_sub(INDENT + GAUGE_X + MIN_GAUGE + 1));
    rows.iter().all(|row| {
        let details = natural_width(&row.details);
        let gap = if details > 0 {
            usize::from(DETAILS_GAP)
        } else {
            0
        };
        natural_width(&row.value) + details + gap <= room
    })
}

pub(super) fn render(buffer: &mut Buffer, area: Rect, cockpit: &Cockpit) {
    if area.is_empty() || area.width < 20 {
        return;
    }
    let (theme, vm) = (&cockpit.theme, &cockpit.vm);
    let x1 = right_edge(area);
    let Some(gpu) = &vm.gpu else {
        put_sides(
            buffer,
            area.y,
            (area.x + INDENT, x1),
            (
                vec![
                    heading(theme, "GPU"),
                    text(90, "  ", "not observed", theme.label),
                ],
                Vec::new(),
            ),
            theme.label,
        );
        return;
    };
    put(
        buffer,
        At {
            x: area.x + INDENT,
            y: area.y,
            right: x1,
        },
        "GPU",
        theme.accent.add_modifier(Modifier::BOLD),
    );

    let mut rows = rows(cockpit, gpu);
    let inline = fits_inline(&rows, area.width);
    let wrapped = if inline {
        None
    } else {
        Some(take_details(&mut rows))
    };
    let gauge_x = area.x + GAUGE_X;
    let gauge_width = gauge_width(&rows, x1.saturating_sub(gauge_x));
    for (index, row) in rows.into_iter().enumerate() {
        let y = area.y + saturating_u16_from_usize(index);
        if y >= area.bottom() {
            break;
        }
        let bar = Rect::new(gauge_x, y, gauge_width, 1);
        render_row(buffer, cockpit, row, bar, (area.x + LABEL_X, x1));
    }
    if let Some(groups) = wrapped {
        render_wrapped(buffer, area, x1, groups, theme);
    }
}

/// The bars leave the text after them what it needs: the gauge's width given `available`
/// columns from its start to the right edge.
fn gauge_width(rows: &[GpuRow], available: u16) -> u16 {
    let need = rows
        .iter()
        .map(|row| natural_width(&row.value) + natural_width(&row.details))
        .max()
        .unwrap_or(0);
    available
        .saturating_sub(saturating_u16_from_usize(need) + DETAILS_GAP + 1)
        .clamp(MIN_GAUGE, MAX_GAUGE)
        .min(available)
}

/// One row: its label from column `label_x`, its bar in `bar`, and its values after the bar up
/// to column `x1`.
fn render_row(
    buffer: &mut Buffer,
    cockpit: &Cockpit,
    row: GpuRow,
    bar: Rect,
    (label_x, x1): (u16, u16),
) {
    let theme = &cockpit.theme;
    put(
        buffer,
        At {
            x: label_x,
            y: bar.y,
            right: x1,
        },
        row.label,
        theme.label,
    );
    match row.bar {
        Bar::Gauge { ratio, fill } => Gauge8 {
            ratio,
            fill,
            track: theme.track,
        }
        .render(bar, buffer),
        Bar::Sparkline => sparkline(buffer, bar, cockpit),
        Bar::None => {}
    }
    put_sides(
        buffer,
        bar.y,
        (bar.right() + 1, x1),
        (row.value, row.details),
        theme.label,
    );
}

/// The details that did not fit beside their gauges, under the gauges: one row for everything
/// when there is only one, else the holders on one and the clocks and the energy on the next.
fn render_wrapped(buffer: &mut Buffer, area: Rect, x1: u16, groups: Groups, theme: &Theme) {
    let below = usize::from(area.height.saturating_sub(3));
    let lines = match below {
        0 => Vec::new(),
        1 => vec![groups.holders.into_iter().chain(groups.others).collect()],
        _ => vec![groups.holders, groups.others],
    };
    for (offset, mut line) in lines.into_iter().enumerate() {
        if let Some(first) = line.first_mut() {
            first.lead = "";
        }
        put_sides(
            buffer,
            area.y + 3 + saturating_u16_from_usize(offset),
            (area.x + LABEL_X, x1),
            (line, Vec::new()),
            theme.label,
        );
    }
}

/// The details that wrap, by group, each group's first segment naming it.
struct Groups {
    holders: Vec<Segment>,
    others: Vec<Segment>,
}

fn take_details(rows: &mut [GpuRow]) -> Groups {
    let name = |mut segments: Vec<Segment>, prefix: &str| {
        if let Some(first) = segments.first_mut() {
            first.parts[0].0 = format!("{prefix}{}", first.parts[0].0);
        }
        segments
    };
    let holders = name(std::mem::take(&mut rows[0].details), "held by ");
    let clocks = name(std::mem::take(&mut rows[1].details), "clocks ");
    let energy = std::mem::take(&mut rows[2].details);
    let mut others: Vec<Segment> = clocks.into_iter().chain(energy).collect();
    for segment in &mut others {
        segment.lead = "   ";
    }
    Groups { holders, others }
}

fn gib_text(mib: u64) -> String {
    derive::gib(mib)
}

fn rows(cockpit: &Cockpit, gpu: &GpuView) -> Vec<GpuRow> {
    let (theme, vm) = (&cockpit.theme, &cockpit.vm);
    vec![
        vram_row(vm.other_holders_mib, gpu, theme),
        power_row(gpu, theme),
        util_row(cockpit, gpu),
    ]
}

/// A reading's segment, or none when it is unknown and the row has something else to say;
/// a row with nothing else says a dash.
fn known_or_dash(reading: Option<Segment>, others: &[&[Segment]], theme: &Theme) -> Vec<Segment> {
    match reading {
        Some(reading) => vec![reading],
        None if others.iter().any(|segments| !segments.is_empty()) => Vec::new(),
        None => vec![text(100, "", "—", theme.label)],
    }
}

fn vram_row(other_holders_mib: u64, gpu: &GpuView, theme: &Theme) -> GpuRow {
    let amounts = gpu.used_mib.zip(gpu.total_mib);
    let danger =
        amounts.is_some_and(|(used, total)| derive::danger(Gauge::Vram, used as f64, total as f64));
    let reading = amounts.map(|(used, total)| {
        let words = format!("{}/{} GiB", gib_text(used), gib_text(total));
        if danger {
            text(100, "", words, theme.danger)
        } else {
            measured(100, "", theme, Family::Gpu, &words)
        }
    });
    let bar = match amounts.filter(|(_, total)| *total > 0) {
        Some((used, total)) => Bar::Gauge {
            ratio: used as f64 / total as f64,
            fill: if danger { theme.danger } else { theme.accent },
        },
        None => Bar::None,
    };

    let mut details = Vec::new();
    let mut add = |priority: u8, label: String| {
        let lead = if details.is_empty() { "   " } else { " · " };
        details.push(text(priority, lead, label, theme.label));
    };
    if let Some(model) = gpu.model_mib {
        add(90, format!("model {}", gib_text(model)));
    }
    // A borrower's memory is its loan, not another app's: named as the window's memory card names it.
    for (rank, loan) in gpu.loans.iter().enumerate() {
        add(
            priority_below(86, 2 * rank),
            format!("{} (loan) {}", loan.holder, gib_text(loan.mib)),
        );
    }
    for (rank, holder) in gpu.others.iter().enumerate() {
        let name = holder.name.as_deref().unwrap_or("process");
        add(
            priority_below(78, 4 * rank),
            format!("{name} {}", gib_text(holder.mib)),
        );
    }
    if gpu.others_rest_mib > 0 {
        add(60, format!("+{}", gib_text(gpu.others_rest_mib)));
    } else if gpu.others.is_empty() && gpu.loans.is_empty() && other_holders_mib > 0 {
        // A daemon that lists no processes: what the used memory has beyond the model's.
        add(72, format!("other {}", gib_text(other_holders_mib)));
    }
    GpuRow {
        label: "VRAM",
        bar,
        value: known_or_dash(reading, &[&details], theme),
        details,
    }
}

fn power_row(gpu: &GpuView, theme: &Theme) -> GpuRow {
    // Power is never a danger: a card at its limit gets the chip below instead.
    let danger = matches!(
        gpu.power_w.zip(gpu.power_limit_w),
        Some((watts, limit)) if derive::danger(Gauge::Power, watts, limit)
    );
    let reading = gpu.power_w.map(|watts| {
        let text_of = match gpu.power_limit_w {
            Some(limit) => format!("{watts:.0}/{limit:.0} W"),
            None => format!("{watts:.0} W"),
        };
        if danger {
            text(100, "", text_of, theme.danger)
        } else {
            measured(100, "", theme, Family::Gpu, &text_of)
        }
    });
    let rest = power_rest(gpu, theme);
    let bar = match gpu
        .power_w
        .zip(gpu.power_limit_w)
        .filter(|(_, limit)| *limit > 0.0)
    {
        Some((watts, limit)) => Bar::Gauge {
            ratio: watts / limit,
            fill: theme.accent,
        },
        None => Bar::None,
    };
    let details = clock_details(gpu, theme);
    let mut value = known_or_dash(reading, &[&rest, &details], theme);
    value.extend(rest);
    GpuRow {
        label: "POWER",
        bar,
        value,
        details,
    }
}

/// What follows the power reading: the chip when the card is held at its power cap, and the
/// temperature.
fn power_rest(gpu: &GpuView, theme: &Theme) -> Vec<Segment> {
    let mut rest = Vec::new();
    if gpu.throttle.iter().any(|reason| reason == "power_cap") {
        rest.push(Segment::chip(
            95,
            "  ",
            "POWER-CAPPED".to_string(),
            theme.warn_chip,
        ));
    }
    if let Some(temp) = gpu.temp_c {
        let words = format!("{temp:.0} °C");
        rest.push(if derive::danger(Gauge::Temp, temp, 0.0) {
            text(70, "  ", words, theme.danger)
        } else {
            measured(70, "  ", theme, Family::Gpu, &words)
        });
    }
    rest
}

/// The clocks the card reports, as `core 2100 · mem 14000 MHz`; none when it reports none.
fn clock_details(gpu: &GpuView, theme: &Theme) -> Vec<Segment> {
    let Some(clocks) = &gpu.clocks else {
        return Vec::new();
    };
    let mut parts = Vec::new();
    for (name, mhz) in [("core", clocks.graphics_mhz), ("mem", clocks.memory_mhz)] {
        if let Some(mhz) = mhz {
            let lead = if parts.is_empty() { "" } else { " · " };
            parts.push((format!("{lead}{name} "), theme.label));
            parts.push((mhz.to_string(), theme.family(Family::Gpu)));
        }
    }
    if parts.is_empty() {
        return Vec::new();
    }
    parts.push((" MHz".to_string(), theme.label));
    vec![Segment::parts(85, "   ", parts)]
}

fn util_row(cockpit: &Cockpit, gpu: &GpuView) -> GpuRow {
    let theme = &cockpit.theme;
    let reading = gpu
        .util_pct
        .map(|util| measured(100, "", theme, Family::Gpu, &format!("{util:.0} %")));
    let mut details = Vec::new();
    // The counters are the model's own: while another one loads, the old run's figure would
    // be read as the new one's.
    let serving = matches!(cockpit.vm.phase, Phase::Running(_) | Phase::Ready);
    if let Some(joules) = cockpit.speed.joules_per_token().filter(|_| serving) {
        details.push(measured(
            80,
            "   ",
            theme,
            Family::Energy,
            &format!("{joules:.1} J/tok"),
        ));
    }
    GpuRow {
        label: "UTIL",
        bar: Bar::Sparkline,
        value: known_or_dash(reading, &[&details], theme),
        details,
    }
}

/// The window's load, one bar per column across all of `area`: each column is the mean of the
/// prepared bars it covers (`ChartData::spark` has more than any gauge is wide), so the first
/// column is always the oldest part of the window and the last the newest. A column none of
/// whose bars has a reading stays blank. Nothing is allocated here.
fn sparkline(buffer: &mut Buffer, area: Rect, cockpit: &Cockpit) {
    let spark = &cockpit.chart.spark;
    let (columns, bars) = (usize::from(area.width), spark.len());
    if columns == 0 || bars == 0 {
        return;
    }
    for column in 0..columns {
        // The bars from `first` up to `end`; a gauge wider than the bars repeats them.
        let first = column * bars / columns;
        let end = ((column + 1) * bars / columns).clamp(first + 1, bars);
        let (sum, known) = spark[first..end]
            .iter()
            .flatten()
            .fold((0_u32, 0_u32), |(sum, known), eighths| {
                (sum + u32::from(*eighths), known + 1)
            });
        // An unknown load is left blank; a load of nothing is the lowest bar.
        if known > 0 {
            let eighths = f64_to_usize_saturating((f64::from(sum) / f64::from(known)).round());
            buffer[(area.x + saturating_u16_from_usize(column), area.y)]
                .set_char(BARS[eighths.min(8)])
                .set_style(cockpit.theme.accent);
        }
    }
}
