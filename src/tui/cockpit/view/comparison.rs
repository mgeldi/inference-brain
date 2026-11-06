//! A compact, read-only copy of the Models table pinned beside the live dashboard.

use super::{INDENT, heading, picker, put_sides, right_edge, text};
use crate::tui::cockpit::model::Phase;
use crate::tui::cockpit::state::Cockpit;
use crate::units::saturating_u16_from_usize;
use ratatui::buffer::Buffer;
use ratatui::layout::Rect;

const MODEL_ROWS: usize = 5;

pub(super) fn wanted_rows(cockpit: &Cockpit) -> u16 {
    if !cockpit.comparison_pinned || matches!(cockpit.vm.phase, Phase::Idle) {
        return 0;
    }
    let count = cockpit.vm.models.len().min(MODEL_ROWS);
    if count == 0 {
        0
    } else {
        saturating_u16_from_usize(count) + 2
    }
}

pub(super) fn render(buffer: &mut Buffer, area: Rect, cockpit: &Cockpit) {
    if area.height < 3 {
        return;
    }
    let theme = &cockpit.theme;
    let bounds = (area.x + INDENT, right_edge(area));
    let visible = usize::from(area.height - 2).min(MODEL_ROWS);
    let rows: Vec<_> = cockpit.vm.models.iter().take(visible).collect();
    let mut left = vec![
        heading(theme, "MODELS"),
        text(90, "  ", "historical averages", theme.label),
    ];
    if rows.len() < cockpit.vm.models.len() {
        left.push(text(
            70,
            "  ",
            format!("{}/{} shown", rows.len(), cockpit.vm.models.len()),
            theme.label,
        ));
    }
    let right = vec![
        text(95, "", "m all", theme.label),
        text(90, "  ", "b unpin", theme.label),
    ];
    put_sides(buffer, area.y, bounds, (left, right), theme.label);
    for (offset, line) in picker::table(cockpit, &rows, None).into_iter().enumerate() {
        put_sides(
            buffer,
            area.y + 1 + saturating_u16_from_usize(offset),
            bounds,
            (line, Vec::new()),
            theme.label,
        );
    }
}
