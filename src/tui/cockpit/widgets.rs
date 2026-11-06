//! Five small widgets: big digits, eighth-block gauges, chips, rules and stacked bars.
//!
//! Each one paints only inside its area (clipped to the buffer) and takes its colours from
//! the `Style`s it is given, which come from the [`Theme`](super::theme::Theme) roles. Gauges,
//! chips, rules and stacked bars are one row tall and use the first row of their area.

use crate::units::{f64_to_usize_saturating, saturating_u16_from_usize};
use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::Style;
use ratatui::text::Span;
use ratatui::widgets::Widget;

fn put(buffer: &mut Buffer, x: u16, y: u16, symbol: char, style: Style) {
    buffer[(x, y)].set_char(symbol).set_style(style);
}

// ---- BigDigits --------------------------------------------------------------------------------

/// One character of the big-digit font: three rows of `▀ ▄ █` and spaces.
struct Glyph {
    width: u16,
    rows: [&'static str; 3],
}

const fn glyph(rows: [&'static str; 3]) -> Glyph {
    Glyph { width: 3, rows }
}

/// A font of six-pixel-tall, three-pixel-wide characters (two pixels per row: `▀` top, `▄`
/// bottom, `█` both). The 2 and the 1 are the spec mockup's; the mockup draws its 9 four
/// columns wide, so the 9 and the rest follow the same style at three.
static GLYPHS: [(char, Glyph); 13] = [
    ('0', glyph(["█▀█", "█ █", "█▄█"])),
    ('1', glyph(["▄█ ", " █ ", "▄█▄"])),
    ('2', glyph(["▀▀█", "▄▀ ", "█▄▄"])),
    ('3', glyph(["▀▀█", " ▀█", "▄▄█"])),
    ('4', glyph(["█ █", "▀▀█", "  █"])),
    ('5', glyph(["█▀▀", "▀▀▄", "▄▄▀"])),
    ('6', glyph(["▄▀▀", "█▄▄", "█▄█"])),
    ('7', glyph(["▀▀█", " ▄▀", " █ "])),
    ('8', glyph(["█▀█", "█▀█", "█▄█"])),
    ('9', glyph(["█▀█", "▀▀█", "▄▄▀"])),
    // The point is one column, so "7.3k" does not fall apart.
    (
        '.',
        Glyph {
            width: 1,
            rows: [" ", " ", "▄"],
        },
    ),
    ('k', glyph(["█  ", "█▄▀", "█▀▄"])),
    ('M', glyph(["█▄█", "█▀█", "█ █"])),
];

/// What any other character draws: a blank of digit width.
static BLANK: Glyph = glyph(["   ", "   ", "   "]);

fn glyph_of(symbol: char) -> &'static Glyph {
    GLYPHS
        .iter()
        .find(|(key, _)| *key == symbol)
        .map_or(&BLANK, |(_, glyph)| glyph)
}

/// A number in three-row block digits: `0-9 . k M`, one blank column between glyphs. Any other
/// character is a blank of digit width. Clipped at the area's right and bottom edges.
pub(crate) struct BigDigits<'a> {
    pub text: &'a str,
    pub style: Style,
}

impl BigDigits<'_> {
    pub(crate) const ROWS: u16 = 3;

    /// Columns `text` takes: its glyphs plus one gap between neighbours (no trailing gap).
    pub(crate) fn width_for(text: &str) -> u16 {
        let mut symbols = text.chars();
        let Some(first) = symbols.next() else {
            return 0;
        };
        symbols.fold(glyph_of(first).width, |total, symbol| {
            total.saturating_add(1 + glyph_of(symbol).width)
        })
    }
}

/// Row `row` of `text` in block digits as cells, left to right: a gap before every glyph but
/// the first.
fn row_cells(text: &str, row: u16) -> impl Iterator<Item = char> + '_ {
    text.chars().enumerate().flat_map(move |(index, symbol)| {
        let gap = if index > 0 { " " } else { "" };
        gap.chars()
            .chain(glyph_of(symbol).rows[usize::from(row)].chars())
    })
}

impl Widget for BigDigits<'_> {
    fn render(self, area: Rect, buffer: &mut Buffer) {
        let area = area.intersection(buffer.area);
        for row in 0..area.height.min(Self::ROWS) {
            // This row's cells, left to right: a gap before every glyph but the first. Zipping
            // with the columns clips at the area's right edge.
            let cells = row_cells(self.text, row);
            for (x, cell) in (area.left()..area.right()).zip(cells) {
                put(buffer, x, area.y + row, cell, self.style);
            }
        }
    }
}

// ---- Gauge8 -----------------------------------------------------------------------------------

/// Left-aligned partial blocks, one to seven eighths.
const PARTIAL_BLOCKS: [char; 7] = ['▏', '▎', '▍', '▌', '▋', '▊', '▉'];

/// A solid bar with eighth-cell precision: full `█` cells in `fill`, one partial cell, and the
/// rest as `█` in `track`. The ratio is clamped to `0..=1`; `NaN` counts as 0.
pub(crate) struct Gauge8 {
    pub ratio: f64,
    pub fill: Style,
    pub track: Style,
}

impl Widget for Gauge8 {
    fn render(self, area: Rect, buffer: &mut Buffer) {
        let area = area.intersection(buffer.area);
        if area.is_empty() {
            return;
        }
        let ratio = if self.ratio.is_nan() {
            0.0
        } else {
            self.ratio.clamp(0.0, 1.0)
        };
        let eighths = f64_to_usize_saturating((ratio * f64::from(area.width) * 8.0).round());
        let (full, partial) = (eighths / 8, eighths % 8);
        for column in 0..usize::from(area.width) {
            let x = area.x + saturating_u16_from_usize(column);
            match column.cmp(&full) {
                std::cmp::Ordering::Less => put(buffer, x, area.y, '█', self.fill),
                std::cmp::Ordering::Equal if partial > 0 => {
                    put(buffer, x, area.y, PARTIAL_BLOCKS[partial - 1], self.fill);
                }
                _ => put(buffer, x, area.y, '█', self.track),
            }
        }
    }
}

// ---- Chip -------------------------------------------------------------------------------------

/// ` text ` with one space of padding each side, in `style` (which carries `REVERSED`).
/// Truncated to the area's width; the closing space appears only if the whole text fits.
pub(crate) struct Chip<'a> {
    pub text: &'a str,
    pub style: Style,
}

impl Chip<'_> {
    /// Columns the whole chip takes.
    pub(crate) fn width(&self) -> u16 {
        saturating_u16_from_usize(Span::raw(self.text).width() + 2)
    }
}

impl Widget for Chip<'_> {
    fn render(self, area: Rect, buffer: &mut Buffer) {
        let area = area.intersection(buffer.area);
        if area.is_empty() {
            return;
        }
        let room = |x: u16| usize::from(area.right() - x);
        let (x, _) = buffer.set_stringn(area.x, area.y, " ", room(area.x), self.style);
        let (end, _) = buffer.set_stringn(x, area.y, self.text, room(x), self.style);
        if usize::from(end - x) == Span::raw(self.text).width() {
            buffer.set_stringn(end, area.y, " ", room(end), self.style);
        }
    }
}

// ---- Rule -------------------------------------------------------------------------------------

/// A thin horizontal line, `─` across the full width.
pub(crate) struct Rule {
    pub style: Style,
}

impl Widget for Rule {
    fn render(self, area: Rect, buffer: &mut Buffer) {
        let area = area.intersection(buffer.area);
        if area.is_empty() {
            return;
        }
        for x in area.left()..area.right() {
            put(buffer, x, area.y, '─', self.style);
        }
    }
}

// ---- StackedBar -------------------------------------------------------------------------------

/// One bar split into parts, each `(share, glyph, style)`. Widths follow the shares by the
/// largest-remainder method (ties go to the earlier part), so they always add up to exactly
/// the area's width. Shares only matter relative to each other; junk (`NaN`, negative,
/// infinite) counts as zero, and with no positive share nothing is drawn.
pub(crate) struct StackedBar<'a> {
    pub parts: &'a [(f64, char, Style)],
}

impl Widget for StackedBar<'_> {
    fn render(self, area: Rect, buffer: &mut Buffer) {
        let area = area.intersection(buffer.area);
        if area.is_empty() {
            return;
        }
        let share = |index: usize| {
            let share = self.parts[index].0;
            if share.is_finite() && share > 0.0 {
                share
            } else {
                0.0
            }
        };
        let total: f64 = (0..self.parts.len()).map(share).sum();
        if total <= 0.0 {
            return;
        }
        let width = usize::from(area.width);
        let quota = |index: usize| share(index) / total * width as f64;
        let whole = |index: usize| f64_to_usize_saturating(quota(index).floor());
        let remainder = |index: usize| quota(index) - quota(index).floor();

        let leftover = width.saturating_sub((0..self.parts.len()).map(whole).sum());
        // A part gets one extra cell when fewer than `leftover` others have a larger
        // remainder (or an equal one and come first).
        let gets_extra = |index: usize| {
            let ahead = (0..self.parts.len())
                .filter(|&other| {
                    remainder(other) > remainder(index)
                        || (remainder(other) == remainder(index) && other < index)
                })
                .count();
            ahead < leftover
        };

        // The cells of every part in turn; zipping with the columns clips at the right edge.
        let cells = self
            .parts
            .iter()
            .enumerate()
            .flat_map(|(index, &(_, symbol, style))| {
                std::iter::repeat_n(
                    (symbol, style),
                    whole(index) + usize::from(gets_extra(index)),
                )
            });
        for (x, (symbol, style)) in (area.x..area.right()).zip(cells) {
            put(buffer, x, area.y, symbol, style);
        }
    }
}
