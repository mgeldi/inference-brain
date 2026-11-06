//! The bar plot: solid bars, marks over them, the level line and the colours, cell by cell.

use super::plot::BarPlot;
use super::speed_history::{Grid, grid};
use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::{Color, Modifier, Style};

const BARS: Style = Style::new().fg(Color::Indexed(4));
const MARKS: Style = Style::new().fg(Color::Indexed(6));
const LINE: Style = Style::new().fg(Color::Indexed(8));

fn painted(plot: &BarPlot, mono: bool) -> Buffer {
    let mut buffer = Buffer::empty(Rect::new(0, 0, 40, 10));
    plot.render(&mut buffer, (1, 1), (BARS, MARKS, LINE), mono);
    buffer
}

fn glyph(buffer: &Buffer, x: u16, y: u16) -> char {
    buffer[(x + 1, y + 1)].symbol().chars().next().unwrap()
}

fn style(buffer: &Buffer, x: u16, y: u16) -> Style {
    buffer[(x + 1, y + 1)].style()
}

/// One bucket a column, as many as the plot is wide.
fn per_column(columns: usize) -> Grid {
    Grid {
        bucket_ms: 1_000,
        buckets: columns,
        per: 1,
    }
}

#[test]
fn a_bar_is_solid_blocks_from_the_bottom_with_its_top_to_an_eighth() {
    let mut plot = BarPlot::new(3, 3);
    // 3 rows are 24 eighths: 11 of 24 is one full cell and three eighths above it.
    plot.bars_of(per_column(3), &[None, Some(11.0), None], 24.0);
    let buffer = painted(&plot, false);
    assert_eq!(glyph(&buffer, 1, 2), '█');
    assert_eq!(glyph(&buffer, 1, 1), '▃');
    assert_eq!(glyph(&buffer, 1, 0), ' ');
    assert_eq!(style(&buffer, 1, 2).fg, BARS.fg);
    // Columns without a value stay empty.
    assert_eq!(glyph(&buffer, 0, 2), ' ');
    assert_eq!(glyph(&buffer, 2, 2), ' ');
}

#[test]
fn bars_of_puts_the_newest_bucket_at_the_right_edge_and_keeps_work_visible() {
    let mut plot = BarPlot::new(6, 2);
    let grid = Grid {
        bucket_ms: 1_000,
        buckets: 3,
        per: 2,
    };
    // The newest bucket is tiny next to the axis: still one eighth.
    plot.bars_of(grid, &[Some(16.0), None, Some(0.01)], 16.0);
    assert_eq!((plot.bar(0), plot.bar(1)), (16, 16));
    assert_eq!((plot.bar(2), plot.bar(3)), (0, 0));
    assert_eq!((plot.bar(4), plot.bar(5)), (1, 1));
}

#[test]
fn full_windows_fill_every_plot_column_for_bars_and_marks() {
    for window_ms in [60_000, 600_000, 3_600_000] {
        for width in [59, 60, 61, 95, 119, 120, 121, 160, 228] {
            let mut plot = BarPlot::new(width, 2);
            let grid = grid(window_ms, plot.columns(), 1_000);
            let values = vec![Some(16.0); grid.buckets];
            plot.bars_of(grid, &values, 16.0);
            assert!(
                (0..plot.columns()).all(|column| plot.bar(column) == 16),
                "{window_ms} ms at {width} columns leaves a gap"
            );
            plot.marks_of(grid, &values, 16.0);
            let mut buffer = Buffer::empty(Rect::new(0, 0, width, 2));
            plot.render(&mut buffer, (0, 0), (BARS, MARKS, LINE), false);
            assert!(
                (0..width).all(|column| buffer[(column, 0)].symbol() == "▔"),
                "{window_ms} ms at {width} columns leaves a gap in the marks"
            );
        }
    }
}

#[test]
fn spreading_buckets_keeps_unknown_history_empty() {
    let mut plot = BarPlot::new(8, 2);
    let grid = grid(3_000, plot.columns(), 1_000);
    plot.bars_of(grid, &[Some(16.0), None, Some(8.0)], 16.0);
    assert_eq!(
        (0..plot.columns())
            .map(|column| plot.bar(column))
            .collect::<Vec<_>>(),
        vec![16, 16, 0, 0, 0, 8, 8, 8]
    );
}

#[test]
fn a_mark_is_a_bold_stroke_and_keeps_the_bars_colour_where_it_crosses_one() {
    let mut plot = BarPlot::new(2, 2);
    // Column 0: a bar to the top, a mark a quarter up. Column 1: no bar, a mark at the top.
    plot.bars_of(per_column(2), &[Some(16.0), None], 16.0);
    plot.marks_of(per_column(2), &[Some(4.0), Some(16.0)], 16.0);
    let buffer = painted(&plot, false);
    // Over empty space: the stroke in the mark colour, bold.
    assert_eq!(glyph(&buffer, 1, 0), '▔');
    assert_eq!(style(&buffer, 1, 0).fg, MARKS.fg);
    assert!(style(&buffer, 1, 0).add_modifier.contains(Modifier::BOLD));
    // Inside the bar: the stroke in the mark colour on the bar's colour, and the bar's other
    // cells stay whole.
    let crossing = style(&buffer, 0, 1);
    assert_eq!(crossing.fg, MARKS.fg);
    assert_eq!(crossing.bg, BARS.fg);
    assert_eq!(glyph(&buffer, 0, 0), '█');
    // Without colour the stroke inside a bar is reversed, so it still shows.
    let mono = painted(&plot, true);
    assert!(style(&mono, 0, 1).add_modifier.contains(Modifier::REVERSED));
}

#[test]
fn a_mark_sits_low_middle_or_high_in_its_cell() {
    let mut plot = BarPlot::new(3, 1);
    // One row: eighths 0 to 7, `max` at 7.
    plot.marks_of(per_column(3), &[Some(1.0), Some(4.0), Some(7.0)], 7.0);
    let buffer = painted(&plot, false);
    assert_eq!(
        (
            glyph(&buffer, 0, 0),
            glyph(&buffer, 1, 0),
            glyph(&buffer, 2, 0)
        ),
        ('▁', '─', '▔')
    );
}

#[test]
fn the_level_line_is_dotted_where_no_bar_is() {
    let mut plot = BarPlot::new(3, 2);
    plot.bars_of(per_column(3), &[Some(16.0), None, None], 16.0);
    plot.line(12);
    let buffer = painted(&plot, true);
    // Over the bar the bar wins; elsewhere the dotted line, in its style, also in mono.
    assert_eq!(glyph(&buffer, 0, 0), '█');
    assert_eq!((glyph(&buffer, 1, 0), glyph(&buffer, 2, 0)), ('╌', '╌'));
    assert_eq!(style(&buffer, 1, 0).fg, LINE.fg);
    assert_eq!(glyph(&buffer, 1, 1), ' ');
}

#[test]
fn a_plot_drawn_partly_outside_the_buffer_stays_inside_it() {
    let mut plot = BarPlot::new(4, 3);
    plot.bars_of(per_column(4), &[Some(24.0); 4], 24.0);
    let mut buffer = Buffer::empty(Rect::new(0, 0, 3, 2));
    plot.render(&mut buffer, (1, 1), (BARS, MARKS, LINE), false);
    assert_eq!(buffer[(2, 1)].symbol(), "█");
}
