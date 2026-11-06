//! The bar plot of the history charts: one solid bar per terminal column, its top drawn to an
//! eighth of a row with the block elements (`▁` to `█`), a line of marks over it for a second
//! series, and an optional dotted level line.
//!
//! A bar is a solid column of block glyphs in the bar style, so a chart reads as bars and not as
//! a grid of dots. A mark is a thin stroke at a third of a row (`▁`, `─` or `▔`, by where it falls
//! in its cell) in the mark style, bold; where it crosses a bar it keeps the bar's colour behind
//! it, so neither series hides the other. Everything is placed by column and eighth the caller
//! computes from absolute time buckets, so the same data always draws the same cells.

use super::speed_history::Grid;
use crate::units::f64_to_usize_saturating;
use ratatui::buffer::Buffer;
use ratatui::style::{Modifier, Style};
use std::ops::Range;

/// A bar's top, by how many eighths of the cell it fills (index 1 to 8).
const BLOCKS: [char; 9] = [' ', '▁', '▂', '▃', '▄', '▅', '▆', '▇', '█'];
/// A level line where no bar is.
const LINE: char = '╌';

/// The styles a plot is painted with; `mono` reverses a mark inside a bar, so it still shows.
#[derive(Clone, Copy)]
struct PlotStyles {
    bars: Style,
    marks: Style,
    line: Style,
    mono: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct BarPlot {
    cells: (u16, u16),
    /// Each column's bar height in eighths of a row; 0 is no bar.
    bars: Vec<usize>,
    /// Each column's mark, in eighths from the bottom.
    marks: Vec<Option<usize>>,
    /// The level line, in eighths from the bottom.
    line: Option<usize>,
}

impl BarPlot {
    pub(crate) fn new(width: u16, height: u16) -> BarPlot {
        BarPlot {
            cells: (width, height),
            bars: vec![0; usize::from(width)],
            marks: vec![None; usize::from(width)],
            line: None,
        }
    }

    /// The columns a [`Grid`] spreads its buckets over: one bar per terminal column.
    pub(crate) fn columns(&self) -> usize {
        usize::from(self.cells.0)
    }

    /// The plot's height in eighths of a row.
    pub(crate) fn eighths(&self) -> usize {
        usize::from(self.cells.1) * 8
    }

    /// The columns of bucket `index` of `count`, the newest at the right edge. Spread the
    /// remainder across the buckets so the full window reaches both edges of the plot.
    fn bucket_columns(&self, grid: Grid, count: usize, index: usize) -> Option<Range<usize>> {
        let bucket = grid.buckets.checked_sub(count - index)?;
        let remainder = self.columns().checked_sub(grid.per * grid.buckets)?;
        let boundary = |bucket| grid.per * bucket + remainder * bucket / grid.buckets;
        let start = boundary(bucket);
        let end = boundary(bucket + 1);
        Some(start..end)
    }

    /// A bar per bucket, `max` at the top; a known value above zero is at least an eighth tall,
    /// so a bucket with work never vanishes.
    pub(crate) fn bars_of(&mut self, grid: Grid, values: &[Option<f64>], max: f64) {
        let eighths = self.eighths();
        for (index, value) in values.iter().enumerate() {
            let (Some(value), Some(columns)) =
                (value, self.bucket_columns(grid, values.len(), index))
            else {
                continue;
            };
            let share = if max > 0.0 {
                (value / max).clamp(0.0, 1.0)
            } else {
                0.0
            };
            let height = f64_to_usize_saturating((share * eighths as f64).round()).max(1);
            for column in columns {
                self.bars[column] = self.bars[column].max(height);
            }
        }
    }

    /// A mark per bucket with a value above zero, `max` at the top.
    pub(crate) fn marks_of(&mut self, grid: Grid, values: &[Option<f64>], max: f64) {
        let top = self.eighths().saturating_sub(1);
        for (index, value) in values.iter().enumerate() {
            let (Some(value), Some(columns)) =
                (value, self.bucket_columns(grid, values.len(), index))
            else {
                continue;
            };
            if *value <= 0.0 || max <= 0.0 {
                continue;
            }
            let at = f64_to_usize_saturating(((value / max).clamp(0.0, 1.0) * top as f64).round());
            for column in columns {
                self.marks[column] = Some(at);
            }
        }
    }

    /// A dotted level line `at` eighths from the bottom, drawn where no bar or mark is.
    pub(crate) fn line(&mut self, at: usize) {
        self.line = Some(at.min(self.eighths().saturating_sub(1)));
    }

    /// Paints the plot with its top left cell at `origin`: bars in `bars`, marks in `marks`
    /// (bold, over the bar's colour where they cross one), the level line in `line`. Without
    /// colour (`mono`) a mark inside a bar is reversed, so it still shows.
    pub(crate) fn render(
        &self,
        buffer: &mut Buffer,
        origin: (u16, u16),
        (bars, marks, line): (Style, Style, Style),
        mono: bool,
    ) {
        let styles = PlotStyles {
            bars,
            marks,
            line,
            mono,
        };
        for x in 0..self.cells.0 {
            self.render_column(buffer, origin, x, &styles);
        }
    }

    /// Paints column `x`, top to bottom, where the buffer has cells.
    fn render_column(&self, buffer: &mut Buffer, origin: (u16, u16), x: u16, styles: &PlotStyles) {
        let rows = usize::from(self.cells.1);
        for y in 0..self.cells.1 {
            let (cell_x, cell_y) = (origin.0 + x, origin.1 + y);
            if !buffer.area.contains((cell_x, cell_y).into()) {
                continue;
            }
            // Eighths from the bottom where this cell starts.
            let floor = (rows - 1 - usize::from(y)) * 8;
            if let Some((glyph, style)) = self.cell_look(usize::from(x), floor, styles) {
                buffer[(cell_x, cell_y)].set_char(glyph).set_style(style);
            }
        }
    }

    /// What the cell of `column` whose bottom edge is `floor` eighths up shows; `None` leaves
    /// it as it is.
    fn cell_look(&self, column: usize, floor: usize, styles: &PlotStyles) -> Option<(char, Style)> {
        let fill = self.bars[column].saturating_sub(floor).min(8);
        let mark = self.marks[column]
            .filter(|at| (floor..floor + 8).contains(at))
            .map(|at| stroke(at - floor));
        match (mark, fill) {
            (Some(glyph), 0) => Some((glyph, styles.marks.add_modifier(Modifier::BOLD))),
            (Some(glyph), _) if styles.mono => Some((
                glyph,
                Style::new().add_modifier(Modifier::REVERSED | Modifier::BOLD),
            )),
            (Some(glyph), _) => {
                let behind = styles
                    .bars
                    .fg
                    .map_or(Style::new(), |fg| Style::new().bg(fg));
                Some((
                    glyph,
                    styles.marks.patch(behind).add_modifier(Modifier::BOLD),
                ))
            }
            (None, 0) => self
                .line
                .is_some_and(|at| (floor..floor + 8).contains(&at))
                .then_some((LINE, styles.line)),
            (None, fill) => Some((BLOCKS[fill], styles.bars)),
        }
    }

    /// The bar height of `column` in eighths, for tests.
    #[cfg(test)]
    pub(crate) fn bar(&self, column: usize) -> usize {
        self.bars[column]
    }
}

/// The stroke for a mark `at` eighths above its cell's bottom: low, middle or high.
fn stroke(at: usize) -> char {
    match at {
        0..=2 => '▁',
        3..=4 => '─',
        _ => '▔',
    }
}
