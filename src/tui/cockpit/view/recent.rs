//! RECENT: the last finished requests, newest first, one row each.

use super::{INDENT, Segment, put_sides, reading, right_edge, text, width_of};
use crate::tui::cockpit::derive;
use crate::tui::cockpit::model::RecentRow;
use crate::tui::cockpit::state::Cockpit;
use crate::tui::cockpit::theme::{Family, Theme};
use crate::units::saturating_u16_from_usize;
use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style};

/// The columns: priority (how long it survives a narrow terminal), width, and heading. Every
/// row gives its cells the same priorities, so the same columns drop from all of them.
const COLUMNS: [(u8, usize, &str); 7] = [
    (100, 10, "RECENT"),
    (90, 8, "prompt"),
    (50, 8, "cached"),
    (80, 7, "out"),
    (40, 11, "first tok"),
    (70, 11, "decode"),
    (60, 10, "total"),
];

/// A cell: right-aligned in its column, except the time, which starts it.
fn cell(column: usize, value: &str, style: Style) -> Segment {
    let (priority, width, _) = COLUMNS[column];
    let padded = if column == 0 {
        format!("{value:<width$}")
    } else {
        format!("{value:>width$}")
    };
    text(priority, "", padded, style)
}

/// A reading of `family` in its column, right-aligned: the number in the family's colour, its
/// unit dim, and the padding before them.
fn measured_cell(column: usize, value: &str, family: Family, theme: &Theme) -> Segment {
    let (priority, width, _) = COLUMNS[column];
    let mut parts = reading(theme, family, value);
    let pad = width.saturating_sub(width_of(value));
    parts[0].0.insert_str(0, &" ".repeat(pad));
    Segment::parts(priority, "", parts).at_least(width)
}

/// The cells of one finished request's row.
fn request_cells(request: &RecentRow, now_ms: u64, theme: &Theme) -> Vec<Segment> {
    let dash = || "—".to_string();
    let cached = derive::cache_pct(request.cached_tokens, request.prompt_tokens)
        .map_or_else(dash, |pct| format!("{pct:.0} %"));
    let first = request
        .ttft_ms
        .map_or_else(dash, |ms| derive::secs(ms as f64 / 1000.0));
    let decode = request
        .decode_tps
        .map_or_else(dash, |tps| format!("{} t/s", derive::rate(tps)));
    // An inferred request's numbers are estimates, and the duration says so.
    let total = format!(
        "{}{}",
        if request.approximate { "~" } else { "" },
        derive::secs(request.duration_ms as f64 / 1000.0)
    );
    vec![
        cell(
            0,
            &derive::time_of_day(request.ended_ms, now_ms),
            theme.label,
        ),
        measured_cell(
            1,
            &derive::compact(request.prompt_tokens),
            Family::Tokens,
            theme,
        ),
        measured_cell(2, &cached, Family::Cache, theme),
        measured_cell(
            3,
            &derive::compact(request.output_tokens),
            Family::Tokens,
            theme,
        ),
        measured_cell(4, &first, Family::Time, theme),
        measured_cell(5, &decode, Family::Speed, theme),
        measured_cell(6, &total, Family::Time, theme),
    ]
}

pub(super) fn render(buffer: &mut Buffer, area: Rect, cockpit: &Cockpit) {
    if area.is_empty() {
        return;
    }
    let (theme, vm) = (&cockpit.theme, &cockpit.vm);
    let bounds = (area.x + INDENT, right_edge(area));
    let head: Vec<Segment> = COLUMNS
        .iter()
        .enumerate()
        .map(|(column, (_, _, label))| {
            let style = if column == 0 {
                theme.accent.add_modifier(Modifier::BOLD)
            } else {
                theme.label
            };
            cell(column, label, style)
        })
        .collect();
    put_sides(buffer, area.y, bounds, (head, Vec::new()), theme.label);

    for (index, request) in vm
        .recent
        .iter()
        .take(usize::from(area.height.saturating_sub(1)))
        .enumerate()
    {
        let cells = request_cells(request, vm.now_ms, theme);
        put_sides(
            buffer,
            area.y + 1 + saturating_u16_from_usize(index),
            bounds,
            (cells, Vec::new()),
            theme.label,
        );
    }
}
