//! The cockpit's screen: the header, the sections, the footer and the pop-ups over them.
//!
//! Render functions take the [`Cockpit`] (its view model and theme) and a buffer, parse
//! nothing and paint only through theme roles. A line of several details is fitted by
//! [`fit_segments`]: whole details are dropped, least important first, and none is ever cut.

mod comparison;
mod confirm;
mod debug;
mod energy;
mod events;
pub(super) mod footer;
mod gateway;
mod gpu;
pub(super) mod header;
pub(super) mod help;
mod history;
mod now;
mod picker;
mod recent;
mod session;
mod settings;
mod speed;
mod tune;

use super::layout::{MIN_HEIGHT, MIN_WIDTH, MainRects, NARROW_WIDTH, Wants, gpu_width, main_rects};
use super::model::Phase;
use super::state::{Cockpit, Overlay};
use super::theme::{Family, Theme};
use super::widgets::{Chip, Rule};
use crate::units::saturating_u16_from_usize;
use ratatui::Frame;
use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::Style;
use ratatui::text::Span;
use ratatui::widgets::{Block, BorderType, Clear, Widget};

/// The whole screen for the current state.
pub(crate) fn draw(frame: &mut Frame, cockpit: &Cockpit) {
    let area = frame.area();
    let theme = &cockpit.theme;
    let rects = rects_for(cockpit, area);
    let buffer = frame.buffer_mut();
    if rects.too_small {
        too_small(buffer, area, theme);
        return;
    }
    header::render(buffer, rects.header, cockpit);
    for y in rects.rules.into_iter().flatten() {
        Rule { style: theme.rule }.render(Rect::new(area.x, y, area.width, 1), buffer);
    }
    now::render(buffer, rects.now, cockpit, rects.narrow);
    if let Some(comparison) = rects.comparison {
        comparison::render(buffer, comparison, cockpit);
    }
    speed::render(buffer, rects.speed, cockpit);
    if let Some(recent) = rects.recent {
        recent::render(buffer, recent, cockpit);
    }
    if let Some(events) = rects.events {
        events::render(buffer, events, cockpit);
    }
    if let Some(hour) = rects.hour {
        history::render_hour(buffer, hour, cockpit);
    }
    for (rect, reading) in [
        (rects.power, history::Reading::Power),
        (rects.util, history::Reading::Load),
    ] {
        if let Some(rect) = rect {
            history::render_gpu(buffer, rect, cockpit, reading);
        }
    }
    gpu::render(buffer, rects.gpu, cockpit);
    session::render(buffer, rects.session, cockpit);
    footer::render(buffer, rects.footer, cockpit);

    match &cockpit.overlay {
        Overlay::None => {}
        Overlay::Help => help::render(buffer, area, cockpit),
        Overlay::Models => picker::render(buffer, area, cockpit),
        Overlay::Tune(tab) => tune::render(buffer, area, cockpit, *tab),
        Overlay::Settings => settings::render(buffer, area, cockpit),
        Overlay::Energy(period) => energy::render(buffer, area, cockpit, *period),
        Overlay::Debug(tab) => debug::render(buffer, area, cockpit, *tab),
        Overlay::Confirm(action) => confirm::render(buffer, area, cockpit, action),
    }
}

/// What each section would like, from what the view model holds and how wide GPU will be.
fn wants(cockpit: &Cockpit, area: Rect) -> Wants {
    let vm = &cockpit.vm;
    Wants {
        comparison_rows: comparison::wanted_rows(cockpit),
        recent_rows: vm.recent.len(),
        events_rows: vm.events.len(),
        now_rows: now::wanted_rows(vm, area.width <= NARROW_WIDTH),
        gpu_rows: gpu::wanted_rows(cockpit, gpu_width(area.width), area.height),
        speed_data: cockpit.chart.has_data(),
        hour_data: cockpit.chart.hour_peak.is_some(),
        gpu_history: cockpit.chart.gpu_known,
        model_loaded: matches!(
            vm.phase,
            Phase::Running(_) | Phase::Ready | Phase::Loading(_)
        ),
    }
}

/// Where the sections go for `cockpit` in `area`.
pub(super) fn rects_for(cockpit: &Cockpit, area: Rect) -> MainRects {
    main_rects(area, wants(cockpit, area))
}

/// What the terminal shows when it is smaller than the cockpit can use.
fn too_small(buffer: &mut Buffer, area: Rect, theme: &Theme) {
    let text = format!("terminal too small, need {MIN_WIDTH}x{MIN_HEIGHT}");
    let shown = fit_words(&text, usize::from(area.width));
    buffer.set_stringn(area.x, area.y, shown, usize::from(area.width), theme.danger);
}

/// A rounded box in the accent colour, titled `title`, over whatever is on screen; returns
/// the rect inside its border.
pub(super) fn frame(buffer: &mut Buffer, rect: Rect, theme: &Theme, title: &str) -> Rect {
    Clear.render(rect, buffer);
    let block = Block::bordered()
        .border_type(BorderType::Rounded)
        .border_style(theme.accent)
        .title(Span::styled(format!(" {title} "), theme.accent));
    let inner = block.inner(rect);
    block.render(rect, buffer);
    inner
}

/// A `width` by `height` rect in the middle of `area`, shrunk to fit inside it.
pub(super) fn centered(area: Rect, width: u16, height: u16) -> Rect {
    let width = width.min(area.width);
    let height = height.min(area.height);
    Rect::new(
        area.x + (area.width - width) / 2,
        area.y + (area.height - height) / 2,
        width,
        height,
    )
}

/// A pop-up `width` by `height` columns and rows if the terminal allows, with a column and a
/// row to spare on every side, centered.
pub(super) fn popup_rect(area: Rect, width: usize, height: usize) -> Rect {
    let room = |wanted: usize, available: u16| {
        u16::try_from(wanted).map_or(available, |wanted| wanted.min(available))
    };
    centered(
        area,
        room(width, area.width.saturating_sub(2)),
        room(height, area.height.saturating_sub(2)),
    )
}

/// The first row of a list of `len` rows that shows `visible` of them with `selected` in view,
/// in the middle once the list scrolls.
pub(super) fn first_visible(selected: usize, len: usize, visible: usize) -> usize {
    selected
        .saturating_sub(visible / 2)
        .min(len.saturating_sub(visible))
}

/// A stretch of one terminal row: from column `x` on row `y`, up to column `right`
/// (exclusive). Named fields, so the column and the row cannot be swapped.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct At {
    pub x: u16,
    pub y: u16,
    pub right: u16,
}

impl At {
    /// Row `y` between the columns of `bounds`, a pair of the first column and the one after
    /// the last.
    pub(super) const fn row((x, right): (u16, u16), y: u16) -> At {
        At { x, y, right }
    }
}

/// The tabs of a pop-up on row `y` from column `x`: the open one has a `▸` and the accent, the
/// others a dot and the label colour.
pub(super) fn tab_row(
    buffer: &mut Buffer,
    At { x, y, right }: At,
    tabs: &[(&str, bool)],
    theme: &Theme,
) {
    let mut x = x;
    for (name, open) in tabs {
        let (glyph, style) = if *open {
            (
                "▸ ",
                theme.accent.add_modifier(ratatui::style::Modifier::BOLD),
            )
        } else {
            ("· ", theme.label)
        };
        x = put(buffer, At { x, y, right }, glyph, style);
        x = put(buffer, At { x, y, right }, name, style);
        x = put(buffer, At { x, y, right }, "    ", style);
    }
}

/// `text` broken into rows of at most `width` columns: at spaces where it can, inside a word
/// longer than a row where it must. Line breaks in `text` stay, and an empty line between two
/// others is an empty row; no text has no rows.
pub(super) fn wrap_words(text: &str, width: usize) -> Vec<String> {
    if width == 0 {
        return Vec::new();
    }
    let mut wrapper = Wrapper {
        width,
        rows: Vec::new(),
        row: String::new(),
        used: 0,
    };
    for line in text.lines() {
        for word in line.split(' ') {
            wrapper.word(word);
        }
        wrapper.end_line();
    }
    wrapper.rows
}

/// The rows of a text being broken, and the one being filled.
struct Wrapper {
    width: usize,
    rows: Vec<String>,
    row: String,
    /// The columns `row` takes.
    used: usize,
}

impl Wrapper {
    /// Adds a word to the row being filled if it fits after a space, else to the next row.
    fn word(&mut self, word: &str) {
        let wide = width_of(word);
        let gap = usize::from(!self.row.is_empty());
        if self.used + gap + wide <= self.width {
            if gap == 1 {
                self.row.push(' ');
            }
            self.row.push_str(word);
            self.used += gap + wide;
            return;
        }
        if !self.row.is_empty() {
            self.rows.push(std::mem::take(&mut self.row));
            self.used = 0;
        }
        if wide <= self.width {
            self.row.push_str(word);
            self.used = wide;
            return;
        }
        // A word longer than a row is cut wherever the row ends.
        for ch in word.chars() {
            let ch_wide = width_of(ch.encode_utf8(&mut [0; 4]));
            if self.used + ch_wide > self.width {
                self.rows.push(std::mem::take(&mut self.row));
                self.used = 0;
            }
            self.row.push(ch);
            self.used += ch_wide;
        }
    }

    /// A line of the text ends: the row being filled is done, even when it is empty.
    fn end_line(&mut self) {
        self.rows.push(std::mem::take(&mut self.row));
        self.used = 0;
    }
}

// ---- fitting ----------------------------------------------------------------------------------

/// One detail of a line: styled parts that stay together, with the separator that goes before
/// it when it follows another.
pub(super) struct Segment {
    /// Higher stays longer. Ties drop the later segment first.
    pub priority: u8,
    /// Printed before the segment unless it is the first one kept.
    pub lead: &'static str,
    pub parts: Vec<(String, Style)>,
    /// Drawn as a chip: padded by a space on each side.
    pub chip: bool,
    /// The columns the segment takes at least: a table cell keeps its column whatever it says.
    pub min_width: usize,
}

impl Segment {
    pub(super) fn text(priority: u8, lead: &'static str, text: String, style: Style) -> Segment {
        Segment {
            priority,
            lead,
            parts: vec![(text, style)],
            chip: false,
            min_width: 0,
        }
    }

    pub(super) fn chip(priority: u8, lead: &'static str, text: String, style: Style) -> Segment {
        Segment {
            chip: true,
            ..Segment::text(priority, lead, text, style)
        }
    }

    /// Several styled parts that stay together.
    pub(super) fn parts(priority: u8, lead: &'static str, parts: Vec<(String, Style)>) -> Segment {
        Segment {
            priority,
            lead,
            parts,
            chip: false,
            min_width: 0,
        }
    }

    pub(super) fn at_least(self, min_width: usize) -> Segment {
        Segment { min_width, ..self }
    }

    fn width(&self) -> usize {
        let text: usize = self.parts.iter().map(|(text, _)| width_of(text)).sum();
        (text + if self.chip { 2 } else { 0 }).max(self.min_width)
    }
}

pub(super) fn width_of(text: &str) -> usize {
    Span::raw(text).width()
}

/// Which of `segments` stay when the line may be `width` columns wide: the lowest priority
/// goes first, a whole segment at a time, until the rest fits. All of them may go.
pub(super) fn fit_segments(segments: &[Segment], width: usize) -> Vec<bool> {
    let mut keep = vec![true; segments.len()];
    while total_width(segments, &keep) > width {
        let victim = (0..segments.len())
            .filter(|&index| keep[index])
            .min_by_key(|&index| (segments[index].priority, std::cmp::Reverse(index)));
        match victim {
            Some(index) => keep[index] = false,
            None => break,
        }
    }
    #[cfg(test)]
    for (segment, _) in segments.iter().zip(&keep).filter(|(_, keep)| **keep) {
        fit_log::record(
            segment
                .parts
                .iter()
                .map(|(text, _)| text.as_str())
                .collect(),
        );
    }
    keep
}

/// The columns the kept segments take together; the first one has no lead.
pub(super) fn total_width(segments: &[Segment], keep: &[bool]) -> usize {
    let mut total = 0;
    let mut first = true;
    for (segment, _) in segments.iter().zip(keep).filter(|(_, keep)| **keep) {
        total += segment.width() + if first { 0 } else { width_of(segment.lead) };
        first = false;
    }
    total
}

/// The columns `segments` take when every one of them is kept.
pub(super) fn natural_width(segments: &[Segment]) -> usize {
    total_width(segments, &vec![true; segments.len()])
}

/// Draws the kept segments from column `x` on row `y`, at most up to `right` (exclusive), and
/// returns the column after the last one. `lead_style` paints the separators.
pub(super) fn put_segments(
    buffer: &mut Buffer,
    At { mut x, y, right }: At,
    segments: &[Segment],
    keep: &[bool],
    lead_style: Style,
) -> u16 {
    let mut first = true;
    for segment in segments
        .iter()
        .zip(keep)
        .filter(|(_, keep)| **keep)
        .map(|(segment, _)| segment)
    {
        if !first {
            x = put(buffer, At { x, y, right }, segment.lead, lead_style);
        }
        first = false;
        let start = x;
        if segment.chip {
            let (text, style) = &segment.parts[0];
            let chip = Chip {
                text,
                style: *style,
            };
            let room = right.saturating_sub(x).min(chip.width());
            chip.render(Rect::new(x, y, room, 1), buffer);
            x += room;
        } else {
            for (text, style) in &segment.parts {
                x = put(buffer, At { x, y, right }, text, *style);
            }
        }
        // A cell narrower than its column leaves the column's rest blank.
        let column_end = start.saturating_add(saturating_u16_from_usize(segment.width()));
        x = x.max(column_end.min(right));
    }
    x
}

/// Columns a section's text is indented from the left edge, and kept clear of the right one.
pub(super) const INDENT: u16 = 2;

/// The column (exclusive) a section's text ends at: the right gutter is as wide as the left.
pub(super) fn right_edge(area: Rect) -> u16 {
    area.right().saturating_sub(INDENT)
}

/// The drop priority `by` steps below `base`. A line sheds its lowest priorities first, and a
/// run of items (steps, streams, holders) steps down one by one; none goes below 0.
pub(super) fn priority_below(base: u8, by: usize) -> u8 {
    base.saturating_sub(u8::try_from(by).unwrap_or(u8::MAX))
}

/// A styled piece of a line.
pub(super) fn text(
    priority: u8,
    lead: &'static str,
    text: impl Into<String>,
    style: Style,
) -> Segment {
    Segment::text(priority, lead, text.into(), style)
}

/// A cell right-aligned in a column `width` wide, which it keeps whatever it says.
pub(super) fn right_cell(priority: u8, width: usize, value: &str, style: Style) -> Segment {
    text(priority, "", format!("{value:>width$}"), style).at_least(width)
}

/// A label and its value, kept together.
pub(super) fn pair(
    priority: u8,
    lead: &'static str,
    label: &str,
    value: impl Into<String>,
    theme: &Theme,
) -> Segment {
    Segment::parts(
        priority,
        lead,
        vec![
            (format!("{label} "), theme.label),
            (value.into(), theme.value),
        ],
    )
}

/// The electricity price as a row shows it while it is not being typed: the figure and its
/// unit, or `not set`, then a dim hint on the key that changes it. `hints` is the hint for a
/// price that is set and for one that is not. The figure is the daemon's tariff, published in
/// the dashboard's energy component.
pub(super) fn price_readout(
    cockpit: &Cockpit,
    hints: (&'static str, &'static str),
) -> Vec<Segment> {
    let theme = &cockpit.theme;
    let tariff = cockpit
        .vm
        .energy
        .as_ref()
        .and_then(|energy| energy.tariff.as_ref());
    match tariff {
        // The figure as the field holds it (up to four decimals), not the two of money amounts.
        Some(tariff) => vec![
            text(
                100,
                "",
                super::derive::price(tariff.per_kwh, &tariff.currency),
                theme.value,
            ),
            text(100, "", "/kWh", theme.label),
            text(40, "   ", hints.0, theme.label),
        ],
        None => vec![
            text(100, "", "not set", theme.label),
            text(40, "   ", hints.1, theme.label),
        ],
    }
}

/// A formatted reading as styled parts: what the formatters write (`0.1 s`, `29.7/31.8 GiB`,
/// `12.1k`) cut at the first space, the number in `family`'s colour and the unit after it in
/// the label colour. A dash (no reading) is all label; a reading without a unit is all number.
pub(super) fn reading(theme: &Theme, family: Family, text: &str) -> Vec<(String, Style)> {
    if text == "—" {
        return vec![(text.to_string(), theme.label)];
    }
    match text.split_once(' ') {
        Some((number, unit)) => vec![
            (number.to_string(), theme.family(family)),
            (format!(" {unit}"), theme.label),
        ],
        None => vec![(text.to_string(), theme.family(family))],
    }
}

/// A number in `family`'s colour followed by its unit or words in the label colour; the unit
/// carries its own leading space.
pub(super) fn quantity(
    theme: &Theme,
    family: Family,
    number: impl Into<String>,
    unit: &str,
) -> Vec<(String, Style)> {
    let mut parts = vec![(number.into(), theme.family(family))];
    if !unit.is_empty() {
        parts.push((unit.to_string(), theme.label));
    }
    parts
}

/// A reading of a family as one segment.
pub(super) fn measured(
    priority: u8,
    lead: &'static str,
    theme: &Theme,
    family: Family,
    text: &str,
) -> Segment {
    Segment::parts(priority, lead, reading(theme, family, text))
}

/// A label and a reading `(family, text)` of a family, kept together.
pub(super) fn pair_of(
    priority: u8,
    lead: &'static str,
    label: &str,
    theme: &Theme,
    (family, text): (Family, &str),
) -> Segment {
    let mut parts = vec![(format!("{label} "), theme.label)];
    parts.extend(reading(theme, family, text));
    Segment::parts(priority, lead, parts)
}

/// A section's name: bold accent.
pub(super) fn heading(theme: &Theme, name: &str) -> Segment {
    text(
        100,
        "",
        name,
        theme.accent.add_modifier(ratatui::style::Modifier::BOLD),
    )
}

/// Draws `left` from column `x0` and `right` flush against column `x1` (exclusive) of row `y`.
/// The two are fitted together, so what is dropped is the least important detail of either;
/// the first right-hand segment's lead is the least gap kept between the sides.
pub(super) fn put_sides(
    buffer: &mut Buffer,
    y: u16,
    (x0, x1): (u16, u16),
    (left, right): (Vec<Segment>, Vec<Segment>),
    lead_style: Style,
) {
    if x1 <= x0 {
        return;
    }
    let left_len = left.len();
    let mut all = left;
    all.extend(right);
    let keep = fit_segments(&all, usize::from(x1 - x0));
    let (left, right) = all.split_at(left_len);
    let (keep_left, keep_right) = keep.split_at(left_len);
    put_segments(buffer, At::row((x0, x1), y), left, keep_left, lead_style);
    if keep_right.iter().any(|kept| *kept) {
        let used = saturating_u16_from_usize(total_width(right, keep_right));
        put_segments(
            buffer,
            At {
                x: x1.saturating_sub(used),
                y,
                right: x1,
            },
            right,
            keep_right,
            lead_style,
        );
    }
}

/// Writes `text` at column `x` of row `y`, clipped at column `right`; returns the column after
/// it.
pub(super) fn put(buffer: &mut Buffer, At { x, y, right }: At, text: &str, style: Style) -> u16 {
    if x >= right {
        return x;
    }
    buffer
        .set_stringn(x, y, text, usize::from(right - x), style)
        .0
}

/// `text` if it fits in `width` columns; else as many whole words as fit, then `…`; else
/// nothing when not even the first word fits.
pub(super) fn fit_words(text: &str, width: usize) -> String {
    let fitted = fit_words_unlogged(text, width);
    #[cfg(test)]
    if !fitted.is_empty() {
        fit_log::record(fitted.clone());
    }
    fitted
}

fn fit_words_unlogged(text: &str, width: usize) -> String {
    if width_of(text) <= width {
        return text.to_string();
    }
    let mut kept = String::new();
    for word in text.split(' ') {
        let candidate = if kept.is_empty() {
            word.to_string()
        } else {
            format!("{kept} {word}")
        };
        // Room for the ellipsis after the last word.
        if width_of(&candidate) + 1 > width {
            break;
        }
        kept = candidate;
    }
    if kept.is_empty() {
        String::new()
    } else {
        format!("{kept}…")
    }
}

/// The pieces the fitting functions kept on this thread since the last call.
#[cfg(test)]
pub(in crate::tui::cockpit) fn take_fit_log() -> Vec<String> {
    fit_log::take()
}

/// What the fitting functions kept, for the tests that check no line ends in the middle of a
/// word: every row that ends in a letter or digit must end in a whole kept piece.
#[cfg(test)]
mod fit_log {
    use std::cell::RefCell;

    thread_local! {
        static KEPT: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
    }

    pub(super) fn record(text: String) {
        KEPT.with(|kept| kept.borrow_mut().push(text));
    }

    pub(in crate::tui::cockpit) fn take() -> Vec<String> {
        KEPT.with(|kept| std::mem::take(&mut *kept.borrow_mut()))
    }
}
